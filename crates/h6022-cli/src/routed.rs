//! Comandi classici con l'app o `h6022 serve` aperti: il dispositivo è già occupato, quindi
//! passano dal server MCP. La configurazione del server viene salvata prima del comando e
//! ripristinata dopo, anche in caso di errore, così l'interfaccia resta com'era.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use h6022_core::TriggerMode;
use h6022_server::proxy::{Proxy, ProxyConfig};
use h6022_usb::{Channel, ChannelMode, SampleRate, VoltageRange};
use serde_json::{Map, Value, json};

use crate::MeasureArgs;
use crate::target::Target;

/// Attesa massima del collegamento TCP che dice se il server è in ascolto.
const PROBE_TIMEOUT: Duration = Duration::from_millis(300);
/// Intervallo di controllo dello stato della registrazione di `capture`.
const CAPTURE_POLL: Duration = Duration::from_millis(50);
/// Attesa massima per la registrazione di `capture`.
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(30);
/// Isteresi e pre-trigger usati dalla misura diretta.
const TRIGGER_HYSTERESIS: f32 = 0.1;
const PRETRIGGER: f32 = 0.5;

/// Vero se un server (app o `h6022 serve`) è in ascolto su `addr`.
pub fn server_listening(addr: SocketAddr) -> bool {
    TcpStream::connect_timeout(&addr, PROBE_TIMEOUT).is_ok()
}

/// `info` attraverso il server: stato e configurazione; firmware e calibrazione non sono esposti.
pub fn info(target: &Target) -> Result<()> {
    session(target, |client| {
        with_restore(client, |_, saved| {
            let config = &saved.config;
            println!("Collegato all'app (o h6022 serve) su {}", target.addr);
            println!("sorgente   {}", text(&saved.status["source"]));
            println!("stato      {}", text(&saved.status["state"]));
            println!(
                "frequenza  {}",
                fmt_value(config["sample_rate_hz"].as_f64(), 0, "Hz")
            );
            let channels = config["channels"].as_u64().unwrap_or(1);
            println!("canali     {channels}");
            for i in 0..channels as usize {
                println!(
                    "  CH{}  portata ±{} V  accoppiamento {}  sonda {}x",
                    i + 1,
                    config["range_v"][i],
                    text(&config["coupling"][i]),
                    config["probe"][i],
                );
            }
            println!("Firmware e calibrazione: chiudi l'app per leggerli dall'USB.");
            Ok(())
        })
    })
}

/// `capture` attraverso il server: stesso CSV di `capture` diretto. `--raw` non è disponibile.
pub fn capture(
    target: &Target,
    rate: SampleRate,
    mode: ChannelMode,
    ranges: [VoltageRange; 2],
    samples: usize,
    out: &Path,
    raw: bool,
) -> Result<()> {
    if target.remote {
        bail!("con un server remoto `capture` non è disponibile: usa `h6022 tool snapshot`");
    }
    if raw {
        bail!("con l'app aperta --raw non è disponibile: chiudi l'app");
    }
    if samples == 0 {
        bail!("--samples deve essere maggiore di zero");
    }
    let dual = mode == ChannelMode::Dual;
    let tmp = std::env::temp_dir().join(format!("h6022-capture-{}.csv", std::process::id()));
    let _ = std::fs::remove_file(&tmp);

    let acquired = session(target, |client| {
        with_restore(client, |client, _| {
            let channels = if dual { 2 } else { 1 };
            let config = obj(json!({
                "sample_rate_hz": f64::from(rate.hz()),
                "channels": channels,
                "range1_v": ranges[0].half_span_volts(),
                "range2_v": ranges[1].half_span_volts(),
                "record_length": samples,
                "mode": "auto",
                // Con un solo canale un trigger su CH2 rimasto dall'app sarebbe rifiutato.
                "trigger_source": 1,
            }));
            client.call("set_config", without_inactive_ch2(config))?;
            client.call("run", Map::new())?;
            let record =
                obj(json!({"path": tmp.to_string_lossy(), "format": "csv", "max_frames": 1}));
            client.call("start_recording", record)?;
            wait_recording(client)?;
            client.call("stop_recording", Map::new())?;
            Ok(())
        })
    });
    let written = acquired.and_then(|_| rewrite(&tmp, out));
    remove_temp(&tmp);
    written?;

    println!("Scritti {samples} campioni per canale in {}", out.display());
    Ok(())
}

/// `measure` attraverso il server, con la stessa stampa di `measure` diretto.
pub fn measure(target: &Target, args: &MeasureArgs) -> Result<()> {
    if !(args.probe1 > 0.0 && args.probe2 > 0.0) {
        bail!("--probe1 e --probe2 devono essere positivi");
    }
    if args.frames == 0 {
        bail!("--frames deve essere maggiore di zero");
    }
    let text = session(target, |client| {
        with_restore(client, |client, _| measure_frames(client, args))
    })?;
    print!("{text}");
    Ok(())
}

/// Errore per i comandi che richiedono l'USB in esclusiva (`bench`, `eeprom`).
pub fn busy(command: &str) -> anyhow::Error {
    anyhow!(
        "`{command}` richiede l'USB in esclusiva, ma l'app o `h6022 serve` lo stanno usando: chiudili, oppure usa `h6022 tool`"
    )
}

/// Connessione al server MCP: il proxy non avvia nulla, il server è già in ascolto.
struct Client {
    runtime: tokio::runtime::Runtime,
    proxy: Proxy,
}

/// Stato del server prima del comando, da ripristinare dopo.
struct Saved {
    config: Value,
    status: Value,
}

impl Client {
    fn connect(target: &Target) -> Result<Self> {
        let config = ProxyConfig {
            addr: target.addr,
            spawn: None,
            token: target.token.clone(),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        Ok(Self {
            runtime,
            proxy: Proxy::new(config),
        })
    }

    fn call(&self, name: &str, args: Map<String, Value>) -> Result<Value> {
        self.runtime
            .block_on(self.proxy.call_json(name, args))
            .map_err(anyhow::Error::msg)
    }

    fn close(self) {
        self.runtime.block_on(self.proxy.close());
    }

    fn save(&self) -> Result<Saved> {
        let config = self.call("get_config", Map::new())?;
        let status = self.call("device_status", Map::new())?;
        Ok(Saved { config, status })
    }

    fn restore(&self, saved: &Saved) -> Result<()> {
        // Con un solo canale il server rifiuta i campi di CH2: li ripristina prima con
        // due canali attivi, poi la configurazione completa torna a un canale.
        if saved.config["channels"].as_u64() == Some(1) {
            let ch2 = obj(json!({
                "channels": 2,
                "range2_v": saved.config["range_v"][1],
                "coupling2": saved.config["coupling"][1],
                "probe2": saved.config["probe"][1],
            }));
            self.call("set_config", ch2)?;
        }
        self.call("set_config", patch_from(&saved.config))?;
        if saved.status["state"].as_str() == Some("stopped") {
            self.call("stop", Map::new())?;
        }
        Ok(())
    }
}

/// Apre la connessione, esegue il comando e la chiude sempre.
fn session<T>(target: &Target, body: impl FnOnce(&Client) -> Result<T>) -> Result<T> {
    let client = Client::connect(target)?;
    let result = body(&client);
    client.close();
    result
}

/// Salva lo stato, esegue il comando e ripristina lo stato anche in caso di errore.
/// Vale l'errore del comando, altrimenti quello del ripristino.
fn with_restore<T>(client: &Client, body: impl FnOnce(&Client, &Saved) -> Result<T>) -> Result<T> {
    let saved = client.save()?;
    let outcome = body(client, &saved);
    let restored = client.restore(&saved);
    let value = outcome?;
    restored?;
    Ok(value)
}

/// Toglie i campi di CH2 da una configurazione a un solo canale: il server li rifiuta.
fn without_inactive_ch2(mut config: Map<String, Value>) -> Map<String, Value> {
    if config.get("channels").and_then(Value::as_u64) == Some(1) {
        for key in ["range2_v", "coupling2", "probe2"] {
            config.remove(key);
        }
    }
    config
}

/// Configurazione per `set_config` che riporta il server allo stato salvato.
fn patch_from(config: &Value) -> Map<String, Value> {
    let mut patch = Map::new();
    for key in [
        "sample_rate_hz",
        "channels",
        "mode",
        "record_length",
        "pretrigger",
        "trigger_source",
        "trigger_slope",
        "trigger_logic",
        "trigger_sequence",
        "trigger_level_v",
        "trigger_hysteresis_v",
        "trigger_holdoff_s",
    ] {
        if let Some(value) = config.get(key).filter(|v| !v.is_null()) {
            patch.insert(key.to_string(), value.clone());
        }
    }
    // Con un solo canale il server rifiuta ogni campo di CH2.
    let active = if config["channels"].as_u64() == Some(1) {
        1
    } else {
        2
    };
    for i in 0..active {
        let n = i + 1;
        patch.insert(format!("range{n}_v"), config["range_v"][i].clone());
        patch.insert(format!("coupling{n}"), config["coupling"][i].clone());
        patch.insert(format!("probe{n}"), config["probe"][i].clone());
    }
    patch
}

/// Configura il server come la misura diretta, la esegue e stampa le misure medie.
fn measure_frames(client: &Client, args: &MeasureArgs) -> Result<String> {
    // Il testo si stampa dopo il ripristino: un pipe chiuso non deve saltarlo.
    let mut out = String::new();
    let dual = args.channels == ChannelMode::Dual;
    let channels = if dual { 2 } else { 1 };
    let config = obj(json!({
        "sample_rate_hz": f64::from(args.rate.hz()),
        "channels": channels,
        "range1_v": args.range1.half_span_volts(),
        "range2_v": args.range2.half_span_volts(),
        "coupling1": "dc",
        "coupling2": "dc",
        "probe1": args.probe1,
        "probe2": args.probe2,
        "mode": mode_name(args.mode),
        "record_length": args.record,
        "pretrigger": PRETRIGGER,
        "trigger_source": match args.trigger_source {
            Channel::Ch1 => 1,
            Channel::Ch2 => 2,
        },
        "trigger_slope": "rising",
        "trigger_level_v": args.trigger_level,
        "trigger_hysteresis_v": TRIGGER_HYSTERESIS,
        "trigger_holdoff_s": 0.0,
    }));
    client.call("set_config", without_inactive_ch2(config))?;
    client.call("run", Map::new())?;

    let frames = u32::try_from(args.frames).context("--frames troppo grande")?;
    let measure_args = obj(json!({"frames": frames, "timeout_s": 5.0 * f64::from(frames)}));
    let view = match client.call("measure", measure_args) {
        Ok(view) => view,
        Err(err) if args.mode == TriggerMode::Normal => {
            return Err(err.context(format!(
                "nessun fronte ha attraversato il livello di trigger di {} V: scegli un livello \
                 dentro il segnale, controlla --probe1/--probe2, oppure usa --mode auto",
                args.trigger_level
            )));
        }
        Err(err) => return Err(err),
    };

    let done = view["frames"].as_u64().unwrap_or(0);
    writeln!(out, "Frame mediati: {done} (attraverso l'app)")?;
    for ch in view["channels"].as_array().into_iter().flatten() {
        let index = ch["channel"].as_u64().unwrap_or(1);
        writeln!(out, "CH{index} (media su {done} frame)")?;
        writeln!(
            out,
            "  vpp        {}",
            fmt_value(ch["vpp"].as_f64(), 3, "V")
        )?;
        writeln!(
            out,
            "  vtop       {}",
            fmt_value(ch["vtop"].as_f64(), 3, "V")
        )?;
        writeln!(
            out,
            "  vbase      {}",
            fmt_value(ch["vbase"].as_f64(), 3, "V")
        )?;
        writeln!(
            out,
            "  vrms       {}",
            fmt_value(ch["vrms"].as_f64(), 3, "V")
        )?;
        writeln!(
            out,
            "  frequenza  {}",
            fmt_value(ch["frequency_hz"].as_f64(), 2, "Hz")
        )?;
        writeln!(
            out,
            "  duty       {}",
            fmt_value(ch["duty_pct"].as_f64(), 1, "%")
        )?;
        writeln!(
            out,
            "  salita     {}",
            fmt_value(ch["rise_s"].as_f64().map(|t| t * 1e6), 3, "µs")
        )?;
        writeln!(
            out,
            "  discesa    {}",
            fmt_value(ch["fall_s"].as_f64().map(|t| t * 1e6), 3, "µs")
        )?;

        let spectrum_args = obj(json!({"channel": index, "window": "flat_top", "peaks": 5}));
        let spectrum = client.call("spectrum", spectrum_args)?;
        writeln!(out, "  picchi spettro FlatTop:")?;
        let peaks = spectrum["peaks"].as_array().cloned().unwrap_or_default();
        if peaks.is_empty() {
            writeln!(out, "    —")?;
        }
        for p in &peaks {
            writeln!(
                out,
                "    {:>12.1} Hz  {:.4} V",
                p["frequency_hz"].as_f64().unwrap_or(0.0),
                p["vrms"].as_f64().unwrap_or(0.0),
            )?;
        }
        writeln!(
            out,
            "  THD        {}",
            fmt_value(spectrum["thd_pct"].as_f64(), 3, "%")
        )?;
    }
    Ok(out)
}

/// Attende la fine della registrazione: con `max_frames` si ferma da sola.
fn wait_recording(client: &Client) -> Result<()> {
    let started = Instant::now();
    loop {
        let status = client.call("device_status", Map::new())?;
        if let Some(error) = status.pointer("/recording/error").and_then(Value::as_str) {
            bail!("registrazione fallita: {error}");
        }
        if status
            .pointer("/recording/running")
            .and_then(Value::as_bool)
            != Some(true)
        {
            return Ok(());
        }
        if started.elapsed() > CAPTURE_TIMEOUT {
            bail!(
                "la registrazione non si è conclusa entro {} s",
                CAPTURE_TIMEOUT.as_secs()
            );
        }
        thread::sleep(CAPTURE_POLL);
    }
}

/// Riscrive il CSV del server nel formato di `capture` diretto: senza la prima colonna.
fn rewrite(tmp: &Path, out: &Path) -> Result<()> {
    // In streaming: con record lunghi il CSV supera il gigabyte.
    let input = File::open(tmp).with_context(|| format!("lettura di {}", tmp.display()))?;
    let file = File::create(out).with_context(|| format!("creazione di {}", out.display()))?;
    let mut w = BufWriter::new(file);
    for line in BufReader::new(input).lines() {
        let line = line.with_context(|| format!("lettura di {}", tmp.display()))?;
        let rest = line.split_once(',').map_or(line.as_str(), |(_, rest)| rest);
        writeln!(w, "{rest}")?;
    }
    w.flush()?;
    Ok(())
}

/// Rimuove il CSV temporaneo e il suo file JSON di accompagnamento.
fn remove_temp(csv: &Path) {
    let _ = std::fs::remove_file(csv);
    let _ = std::fs::remove_file(csv.with_extension("json"));
}

/// Nome della modalità di trigger nel protocollo del server.
fn mode_name(mode: TriggerMode) -> &'static str {
    match mode {
        TriggerMode::Auto => "auto",
        TriggerMode::Normal => "normal",
        TriggerMode::Single => "single",
        TriggerMode::Roll => "roll",
    }
}

/// Testo di un valore JSON, o "—" se non è testo.
fn text(value: &Value) -> String {
    value.as_str().unwrap_or("—").to_string()
}

/// Argomenti JSON come mappa; un valore che non è un oggetto dà una mappa vuota.
fn obj(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// Valore con decimali e unità, oppure "—" se assente.
fn fmt_value(value: Option<f64>, decimals: usize, unit: &str) -> String {
    match value {
        Some(v) => format!("{v:.decimals$} {unit}"),
        None => "—".to_string(),
    }
}
