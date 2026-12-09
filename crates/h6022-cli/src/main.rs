//! Riga di comando `h6022` per gli oscilloscopi Hantek 6022BE e 6022BL.

mod agent;
mod guide;
mod parse;
mod routed;
mod target;

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use h6022_core::hardware::{HardwareSource, ReconnectingSource};
use h6022_core::sim::SimulatedSource;
use h6022_core::{
    Engine, EngineConfig, EngineHandle, Frame, SampleSource, Slope, TriggerConfig, TriggerKind,
    TriggerMode,
};
use h6022_dsp::{Measurements, Waveform, Window};
use h6022_usb::{
    AcquisitionConfig, Block, Channel, ChannelMode, Coupling, Hantek6022, SampleRate, StreamConfig,
    StreamStats, VoltageRange, fault,
};

use parse::{parse_channels, parse_mode, parse_range, parse_rate, parse_trigger_source, parse_u16};

#[derive(Parser)]
#[command(
    name = "h6022",
    version,
    about = "Riga di comando per gli oscilloscopi Hantek 6022BE e 6022BL"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Mostra versione del firmware, configurazione e calibrazione.
    Info,
    /// Acquisisce campioni e li salva in CSV (in volt) o in byte grezzi con --raw.
    Capture {
        /// Frequenza di campionamento, per esempio 48M, 500k, 20000.
        #[arg(long, value_parser = parse_rate)]
        rate: SampleRate,
        /// Numero di canali acquisiti: 1 o 2.
        #[arg(long, value_parser = parse_channels)]
        channels: ChannelMode,
        /// Portata del canale 1 in volt: 5, 2.5, 1, 0.5.
        #[arg(long, value_parser = parse_range)]
        range1: VoltageRange,
        /// Portata del canale 2 in volt: 5, 2.5, 1, 0.5. Ignorata con un solo canale.
        #[arg(long, value_parser = parse_range, default_value = "5")]
        range2: VoltageRange,
        /// Campioni per canale.
        #[arg(long)]
        samples: usize,
        /// File di uscita.
        #[arg(long)]
        out: PathBuf,
        /// Scrive i byte grezzi interleaved invece del CSV.
        #[arg(long)]
        raw: bool,
    },
    /// Misura il throughput dello streaming per un numero di secondi.
    Bench {
        /// Frequenza di campionamento, per esempio 48M, 500k, 20000.
        #[arg(long, value_parser = parse_rate)]
        rate: SampleRate,
        /// Numero di canali acquisiti: 1 o 2.
        #[arg(long, value_parser = parse_channels)]
        channels: ChannelMode,
        /// Durata della misura in secondi.
        #[arg(long)]
        seconds: f64,
    },
    /// Stampa un tratto della EEPROM in esadecimale.
    Eeprom {
        /// Offset di partenza, decimale o con prefisso 0x.
        #[arg(long, value_parser = parse_u16)]
        offset: u16,
        /// Numero di byte da leggere, decimale o con prefisso 0x.
        #[arg(long, value_parser = parse_u16)]
        len: u16,
    },
    /// Misura tensione, frequenza e spettro su più frame sincronizzati.
    Measure(MeasureArgs),
    /// Avvia il server MCP e WebSocket senza interfaccia grafica.
    Serve {
        /// Porta su 127.0.0.1, o su tutte le interfacce con --lan.
        #[arg(long, default_value_t = h6022_server::DEFAULT_PORT)]
        port: u16,
        /// Usa il simulatore invece del dispositivo.
        #[arg(long)]
        sim: bool,
        #[command(flatten)]
        lan: LanArgs,
        /// Dopo questi secondi senza client ferma lo stream USB e lo riavvia al primo client
        /// (`/link`, `/ws`, una chiamata MCP o `h6022 tool`, una registrazione). 0: mai.
        #[arg(long, value_name = "SECONDI", default_value_t = 0)]
        idle_after: u64,
        /// Si ferma alla chiusura di stdin: usato da `mcp-proxy` per il server che avvia.
        #[arg(long, hide = true)]
        stop_on_stdin_eof: bool,
    },
    /// Proxy MCP su stdio per Claude Code: si collega al server o lo avvia al primo uso.
    McpProxy {
        /// Porta del server.
        #[arg(long, default_value_t = h6022_server::DEFAULT_PORT)]
        port: u16,
        /// Server su un altro computer (`h6022 serve --lan`) o H6022_HOST: niente avvio automatico.
        #[arg(long)]
        host: Option<String>,
        /// Segreto del server remoto. Preferisci la variabile H6022_TOKEN.
        #[arg(long)]
        token: Option<String>,
        /// Se il server non è attivo, avvialo con il simulatore.
        #[arg(long)]
        sim: bool,
        /// Non avviare il server: ci si collega soltanto.
        #[arg(long)]
        no_spawn: bool,
    },
}

#[derive(Args)]
struct MeasureArgs {
    /// Frequenza di campionamento, per esempio 48M, 500k, 20000.
    #[arg(long, value_parser = parse_rate)]
    rate: SampleRate,
    /// Numero di canali acquisiti: 1 o 2.
    #[arg(long, value_parser = parse_channels)]
    channels: ChannelMode,
    /// Portata del canale 1 in volt: 5, 2.5, 1, 0.5.
    #[arg(long, value_parser = parse_range)]
    range1: VoltageRange,
    /// Portata del canale 2 in volt: 5, 2.5, 1, 0.5. Ignorata con un solo canale.
    #[arg(long, value_parser = parse_range, default_value = "5")]
    range2: VoltageRange,
    /// Campioni per canale in ogni frame.
    #[arg(long, default_value_t = 100_000)]
    record: usize,
    /// Numero di frame da raccogliere e mediare.
    #[arg(long, default_value_t = 5)]
    frames: usize,
    /// Livello del trigger in volt.
    #[arg(long, default_value_t = 1.5, allow_negative_numbers = true)]
    trigger_level: f32,
    /// Sorgente del trigger: 1 o 2 (2 richiede --channels 2).
    #[arg(long, value_parser = parse_trigger_source, default_value = "1")]
    trigger_source: Channel,
    /// Modalità del trigger: auto o normal.
    #[arg(long, value_parser = parse_mode)]
    mode: TriggerMode,
    /// Attenuazione della sonda sul canale 1, per esempio 10 per una sonda x10.
    #[arg(long, default_value_t = 1.0)]
    probe1: f32,
    /// Attenuazione della sonda sul canale 2.
    #[arg(long, default_value_t = 1.0)]
    probe2: f32,
    /// Usa il simulatore invece del dispositivo.
    #[arg(long)]
    sim: bool,
}

fn main() -> Result<()> {
    // Uscita troncata (`| head`): println! va in panic sul pipe chiuso. Il messaggio non
    // si stampa e il panic risale fino a qui, così i Drop (dispositivo, server) girano.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !is_closed_stdout(info.payload()) {
            default_hook(info);
        }
    }));
    match std::panic::catch_unwind(run) {
        Ok(result) => result,
        Err(payload) if is_closed_stdout(payload.as_ref()) => Ok(()),
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

/// Vero per il panic di println! quando stdout non accetta più dati.
fn is_closed_stdout(payload: &(dyn std::any::Any + Send)) -> bool {
    let text = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied());
    text.is_some_and(|t| t.starts_with("failed printing to stdout"))
}

fn run() -> Result<()> {
    let tools = h6022_server::tools::H6022Mcp::tool_definitions();
    let root = || {
        Cli::command()
            .subcommand(agent::command(&tools))
            .disable_help_subcommand(true)
            .subcommand(guide::command())
    };
    let matches = root().get_matches();
    match matches.subcommand() {
        Some((agent::NAME, sub)) => return agent::run(&tools, sub),
        Some((guide::NAME, sub)) => {
            let path: Vec<String> = sub
                .get_many::<String>("command")
                .into_iter()
                .flatten()
                .cloned()
                .collect();
            return guide::run(root(), &path);
        }
        _ => {}
    }
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    // Con l'app o `serve` aperti l'USB è occupato: i comandi passano dal server.
    let port = std::env::var("H6022_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(h6022_server::DEFAULT_PORT);
    if let Command::Measure(args) = &cli.command
        && args.trigger_source == Channel::Ch2
        && args.channels == ChannelMode::Single
    {
        bail!("--trigger-source 2 richiede --channels 2");
    }
    // H6022_HOST vale solo per i comandi che il server sa servire: `serve`, `bench`, `eeprom`
    // e la simulazione restano locali anche se la variabile è rimasta impostata.
    let follows_host = match &cli.command {
        Command::Info | Command::Capture { .. } => true,
        Command::Measure(args) => !args.sim,
        _ => false,
    };
    let target = if follows_host {
        target::Target::from_env(port)?
    } else {
        target::Target::local(port)
    };
    let routed = routed::server_listening(target.addr);
    let uses_server = !matches!(
        cli.command,
        Command::Serve { .. } | Command::McpProxy { .. }
    );
    if target.remote && uses_server && !routed {
        bail!(
            "nessun server su {}: avvia `h6022 serve --lan` sul computer remoto",
            target.addr
        );
    }
    match cli.command {
        Command::Info if routed => routed::info(&target),
        Command::Capture {
            rate,
            channels,
            range1,
            range2,
            samples,
            out,
            raw,
        } if routed => routed::capture(
            &target,
            rate,
            channels,
            [range1, range2],
            samples,
            &out,
            raw,
        ),
        Command::Bench { .. } if routed => Err(routed::busy("bench")),
        Command::Eeprom { .. } if routed => Err(routed::busy("eeprom")),
        Command::Measure(args) if routed && !args.sim => routed::measure(&target, &args),
        Command::Info => info(),
        Command::Capture {
            rate,
            channels,
            range1,
            range2,
            samples,
            out,
            raw,
        } => capture(rate, channels, [range1, range2], samples, &out, raw),
        Command::Bench {
            rate,
            channels,
            seconds,
        } => bench(rate, channels, seconds),
        Command::Eeprom { offset, len } => eeprom(offset, len),
        Command::Measure(args) => run_measure(&args),
        Command::Serve {
            port,
            sim,
            lan,
            idle_after,
            stop_on_stdin_eof,
        } => serve(port, sim, &lan, idle_after, stop_on_stdin_eof),
        Command::McpProxy {
            port,
            host,
            token,
            sim,
            no_spawn,
        } => mcp_proxy(
            target::Target::resolve(host, port, token)?,
            port,
            sim,
            no_spawn,
        ),
    }
}

/// Apre il dispositivo e applica frequenza e numero di canali.
fn open_with(rate: SampleRate, mode: ChannelMode) -> Result<Hantek6022> {
    let mut dev = Hantek6022::open().context("apertura dell'Hantek 6022")?;
    dev.set_sample_rate(rate)?;
    dev.set_channel_mode(mode)?;
    Ok(dev)
}

fn info() -> Result<()> {
    let dev = Hantek6022::open().context("apertura dell'Hantek 6022")?;
    println!("Modello: Hantek {}", dev.model().name());
    println!("Firmware: 0x{:04X}", dev.firmware_version());
    if let Some(info) = dev.firmware_info()? {
        println!("Errore del firmware: {}", fault::describe(info.fault));
    }

    let cfg = dev.config();
    println!("Frequenza di campionamento: {}", cfg.sample_rate.label());
    println!("Canali: {}", mode_label(cfg.mode));
    for (i, range) in cfg.range.iter().enumerate() {
        println!(
            "CH{}: portata {}, accoppiamento {}",
            i + 1,
            range_label(*range),
            coupling_label(cfg.coupling[i])
        );
    }

    let cal = dev.calibration();
    println!();
    println!("Calibrazione (offset in conteggi ADC, gain):");
    println!(
        "{:<8}{:<12}{:>12}{:>12}",
        "canale", "portata", "offset", "gain"
    );
    for (i, channel) in [Channel::Ch1, Channel::Ch2].into_iter().enumerate() {
        for range in VoltageRange::all() {
            println!(
                "{:<8}{:<12}{:>12.3}{:>12.4}",
                format!("CH{}", i + 1),
                range_label(range),
                cal.offset(channel, range),
                cal.gain(channel, range)
            );
        }
    }
    Ok(())
}

fn capture(
    rate: SampleRate,
    mode: ChannelMode,
    ranges: [VoltageRange; 2],
    samples: usize,
    out: &Path,
    raw: bool,
) -> Result<()> {
    if samples == 0 {
        bail!("--samples deve essere maggiore di zero");
    }
    let dual = mode == ChannelMode::Dual;

    let mut dev = open_with(rate, mode)?;
    dev.set_voltage_range(Channel::Ch1, ranges[0])?;
    dev.set_voltage_range(Channel::Ch2, ranges[1])?;
    let acquired = acquire(&mut dev, dual, samples);
    let stopped = dev.stop();
    let (ch1, ch2) = acquired?;
    stopped?;

    let file = File::create(out).with_context(|| format!("creazione di {}", out.display()))?;
    let mut w = BufWriter::new(file);
    if raw {
        if dual {
            for (a, b) in ch1.iter().zip(ch2.iter()) {
                w.write_all(&[*a, *b])?;
            }
        } else {
            w.write_all(&ch1)?;
        }
    } else {
        let cal = dev.calibration();
        let mut v1 = Vec::with_capacity(samples);
        cal.to_volts_slice(Channel::Ch1, ranges[0], &ch1, &mut v1);
        let mut v2 = Vec::with_capacity(samples);
        if dual {
            cal.to_volts_slice(Channel::Ch2, ranges[1], &ch2, &mut v2);
        }

        let rate_hz = f64::from(rate.hz());
        writeln!(w, "t_s,ch1_v{}", if dual { ",ch2_v" } else { "" })?;
        for (i, a) in v1.iter().enumerate() {
            let t = i as f64 / rate_hz;
            write!(w, "{t:.9},{a:.6}")?;
            if dual {
                write!(w, ",{:.6}", v2[i])?;
            }
            writeln!(w)?;
        }
    }
    w.flush()?;

    println!("Scritti {samples} campioni per canale in {}", out.display());
    Ok(())
}

/// Trasferimenti dimensionati sulla frequenza e sui canali correnti del dispositivo.
fn stream_config(dev: &Hantek6022) -> StreamConfig {
    let config = dev.config();
    StreamConfig::for_rate(config.sample_rate, config.mode)
}

/// Legge blocchi finché ogni canale attivo ha almeno `samples` campioni, poi tronca.
fn acquire(dev: &mut Hantek6022, dual: bool, samples: usize) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut stream = dev.start_stream(stream_config(dev))?;
    let mut block = Block::default();
    let mut ch1 = Vec::with_capacity(samples);
    let mut ch2 = Vec::with_capacity(if dual { samples } else { 0 });
    while ch1.len() < samples || (dual && ch2.len() < samples) {
        block.ch1.clear();
        block.ch2.clear();
        stream.next_block(&mut block)?;
        ch1.extend_from_slice(&block.ch1);
        ch2.extend_from_slice(&block.ch2);
    }
    ch1.truncate(samples);
    ch2.truncate(samples);
    Ok((ch1, ch2))
}

fn bench(rate: SampleRate, mode: ChannelMode, seconds: f64) -> Result<()> {
    let limit = match Duration::try_from_secs_f64(seconds) {
        Ok(d) if !d.is_zero() => d,
        _ => bail!("--seconds deve essere un numero positivo"),
    };

    let mut dev = open_with(rate, mode)?;
    let measured = measure(&mut dev, limit);
    let stopped = dev.stop();
    let (stats, overflows) = measured?;
    stopped?;

    let measured_mbs = stats.megabytes_per_second();
    let expected_mbs = rate.bytes_per_second(mode) as f64 / 1e6;
    println!("Frequenza di campionamento: {}", rate.label());
    println!("Canali: {}", mode_label(mode));
    println!(
        "Byte ricevuti: {}, trasferimenti: {}, durata: {:.2} s",
        stats.bytes,
        stats.transfers,
        stats.elapsed.as_secs_f64()
    );
    println!("MB/s misurati: {measured_mbs:.2}");
    println!("MB/s attesi: {expected_mbs:.2}");
    println!("Rapporto: {:.1} %", measured_mbs / expected_mbs * 100.0);
    match overflows {
        Some(0) => println!("FIFO piena: mai, flusso continuo"),
        Some(n) => println!(
            "FIFO piena: {n} volte (contatore modulo 65536); segmenti ricevuti: {}, ognuno senza perdite",
            stats.segments
        ),
        None => println!(
            "FIFO piena: non rilevabile con il firmware {:#06x}",
            dev.firmware_version()
        ),
    }
    if let Some(info) = dev.firmware_info()?
        && info.fault != fault::NONE
    {
        println!("Errore del firmware: {}", fault::describe(info.fault));
    }
    Ok(())
}

/// Riceve blocchi per la durata indicata e restituisce le statistiche dello stream
/// e il contatore di FIFO piena.
fn measure(dev: &mut Hantek6022, limit: Duration) -> Result<(StreamStats, Option<u16>)> {
    let mut stream = dev.start_stream(stream_config(dev))?;
    let mut block = Block::default();
    let started = Instant::now();
    while started.elapsed() < limit {
        block.ch1.clear();
        block.ch2.clear();
        stream.next_block(&mut block)?;
    }
    // Letto con lo stream ancora aperto: dopo la chiusura della coda la FIFO si riempie.
    let overflows = dev.overflow_count()?;
    Ok((stream.stats(), overflows))
}

/// Timeout massimo per ricevere un frame dal motore.
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);
/// Isteresi del trigger in volt.
const TRIGGER_HYSTERESIS: f32 = 0.1;
/// Frazione del frame prima del trigger.
const PRETRIGGER: f32 = 0.5;

/// Avvia motore e server, poi resta in attesa finché il processo non viene interrotto.
/// Modalità LAN di `serve`.
#[derive(Debug, clap::Args)]
struct LanArgs {
    /// Ascolta su tutte le interfacce: il server è raggiungibile dalla rete locale. I client
    /// remoti scrivono file solo dentro ~/h6022-recordings, entro la quota.
    #[arg(long)]
    lan: bool,
    /// Segreto chiesto ai client remoti come `Authorization: Bearer <token>`. Preferisci la
    /// variabile H6022_TOKEN: un argomento è visibile agli altri utenti nell'elenco processi.
    #[arg(long, requires = "lan")]
    token: Option<String>,
    /// Nome accettato nell'intestazione Host oltre agli indirizzi IP, per esempio pi.local.
    /// Ripetibile.
    #[arg(long = "allow-host", value_name = "NOME", requires = "lan")]
    allow_host: Vec<String>,
    /// Spazio massimo della cartella delle registrazioni, in MB.
    #[arg(long, value_name = "MB", requires = "lan", default_value_t = h6022_server::access::DEFAULT_QUOTA_BYTES >> 20)]
    quota_mb: u64,
}

impl LanArgs {
    /// Regole del server, `None` senza --lan. Il token viene da --token o da H6022_TOKEN.
    fn remote(&self) -> Result<Option<h6022_server::RemoteAccess>> {
        if !self.lan {
            return Ok(None);
        }
        let token = self
            .token
            .clone()
            .or_else(|| std::env::var("H6022_TOKEN").ok())
            .filter(|t| !t.is_empty());
        if token
            .as_ref()
            .is_some_and(|t| t.chars().any(char::is_whitespace))
        {
            anyhow::bail!("il token non può contenere spazi");
        }
        Ok(Some(h6022_server::RemoteAccess {
            token,
            quota_bytes: self.quota_mb.saturating_mul(1 << 20),
            extra_hosts: self.allow_host.clone(),
        }))
    }
}

fn serve(
    port: u16,
    sim: bool,
    lan: &LanArgs,
    idle_after: u64,
    stop_on_stdin_eof: bool,
) -> Result<()> {
    let remote = lan.remote()?;
    let (source, name): (Box<dyn SampleSource>, &'static str) = if sim {
        (Box::new(SimulatedSource::bench_default()), "simulator")
    } else {
        // Il server parte anche senza Hantek: lo cerca da solo e lo segnala ai client.
        (Box::new(ReconnectingSource::new()), "hardware")
    };
    let config = EngineConfig {
        acquisition: AcquisitionConfig {
            sample_rate: SampleRate::nearest(1e6),
            mode: ChannelMode::Dual,
            range: [VoltageRange::V5; 2],
            coupling: [Coupling::Dc; 2],
        },
        trigger: TriggerConfig {
            source: Channel::Ch1,
            kind: TriggerKind::Edge {
                slope: Slope::Rising,
            },
            level: 1.5,
            hysteresis: TRIGGER_HYSTERESIS,
            holdoff: 0.0,
        },
        mode: TriggerMode::Auto,
        record_length: 10_000,
        pretrigger: PRETRIGGER,
        probe: [1.0, 1.0],
    };
    let engine = Engine::start(source, config)?;
    if idle_after > 0 {
        engine.set_idle_after(Some(std::time::Duration::from_secs(idle_after)));
    }
    let ip = if remote.is_some() {
        [0, 0, 0, 0]
    } else {
        [127, 0, 0, 1]
    };
    let server_config = h6022_server::ServerConfig {
        addr: std::net::SocketAddr::from((ip, port)),
        remote: remote.clone(),
    };
    let server = h6022_server::spawn(engine.clone(), name, server_config)?;
    let addr = server.addr();
    match &remote {
        None => {
            println!("MCP:       http://{addr}/mcp");
            println!("WebSocket: ws://{addr}/ws");
            println!("Per Claude Code: claude mcp add h6022 -- h6022 mcp-proxy");
        }
        Some(r) => {
            let port = addr.port();
            println!("Modalità LAN: in ascolto su {addr}");
            println!("MCP:       http://<indirizzo-ip>:{port}/mcp");
            println!("WebSocket: ws://<indirizzo-ip>:{port}/ws");
            println!(
                "File dei client remoti: solo in ~/h6022-recordings, quota {} MB",
                r.quota_bytes >> 20
            );
            if r.token.is_some() {
                println!(
                    "Da un altro computer: claude mcp add --transport http h6022 \\\n  http://<indirizzo-ip>:{port}/mcp --header \"Authorization: Bearer <token>\""
                );
            } else {
                eprintln!(
                    "Attenzione: senza --token o H6022_TOKEN chiunque sia nella rete può usare l'oscilloscopio."
                );
                println!(
                    "Da un altro computer: claude mcp add --transport http h6022 http://<indirizzo-ip>:{port}/mcp"
                );
            }
        }
    }
    if idle_after > 0 {
        println!(
            "Senza client per {idle_after} s lo stream USB si ferma e riparte al primo client."
        );
    }
    // Con SIGINT o SIGTERM ferma server e streaming: un processo terminato a metà
    // di uno streaming lascia il firmware senza risposta.
    let (tx, rx) = std::sync::mpsc::channel();
    if stop_on_stdin_eof {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
            let _ = tx.send(());
        });
    }
    ctrlc::set_handler(move || {
        let _ = tx.send(());
    })?;
    let _ = rx.recv();
    server.shutdown();
    engine.shutdown()?;
    Ok(())
}

/// Proxy MCP su stdio. Stdout è riservato al protocollo: nessuna stampa.
fn mcp_proxy(target: target::Target, port: u16, sim: bool, no_spawn: bool) -> Result<()> {
    let spawn = if no_spawn || target.remote {
        None
    } else {
        let mut args = ["serve", "--port", &port.to_string(), "--stop-on-stdin-eof"]
            .map(String::from)
            .to_vec();
        if sim {
            args.push("--sim".to_string());
        }
        let program = std::env::current_exe().context("percorso dell'eseguibile")?;
        Some(h6022_server::proxy::SpawnCommand {
            program: program.to_string_lossy().into_owned(),
            args,
        })
    };
    let config = h6022_server::proxy::ProxyConfig {
        addr: target.addr,
        spawn,
        token: target.token,
    };
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(h6022_server::proxy::serve_stdio(config))
}

/// Raccoglie `frames` frame dal motore e stampa le misure medie per canale.
fn run_measure(args: &MeasureArgs) -> Result<()> {
    if !(args.probe1 > 0.0 && args.probe2 > 0.0) {
        bail!("--probe1 e --probe2 devono essere positivi");
    }
    if args.frames == 0 {
        bail!("--frames deve essere maggiore di zero");
    }
    let dual = args.channels == ChannelMode::Dual;
    let config = EngineConfig {
        acquisition: AcquisitionConfig {
            sample_rate: args.rate,
            mode: args.channels,
            range: [args.range1, args.range2],
            coupling: [Coupling::Dc, Coupling::Dc],
        },
        trigger: TriggerConfig {
            source: args.trigger_source,
            kind: TriggerKind::Edge {
                slope: Slope::Rising,
            },
            level: args.trigger_level,
            hysteresis: TRIGGER_HYSTERESIS,
            holdoff: 0.0,
        },
        mode: args.mode,
        record_length: args.record,
        pretrigger: PRETRIGGER,
        probe: [args.probe1, args.probe2],
    };

    let source: Box<dyn SampleSource> = if args.sim {
        Box::new(SimulatedSource::bench_default())
    } else {
        Box::new(HardwareSource::open().context("apertura dell'Hantek 6022")?)
    };
    let engine = Engine::start(source, config)?;
    let collected = collect_frames(&engine, args.frames).map_err(|err| {
        if args.rate.is_segmented(args.channels) {
            // Il motore non costruisce un record a cavallo di due segmenti.
            err.context(format!(
                "a {} con {} il flusso supera i 45 MB/s dell'USB e arriva in segmenti \
                 continui di poche migliaia di campioni: riduci --record, per esempio a 2000",
                args.rate.label(),
                if dual { "due canali" } else { "un canale" }
            ))
        } else if args.mode != TriggerMode::Auto {
            // In normal senza fronti il motore non pubblica nulla.
            err.context(format!(
                "nessun fronte ha attraversato il livello di trigger di {} V: scegli un livello \
                 dentro il segnale, controlla --probe1/--probe2, oppure usa --mode auto",
                args.trigger_level
            ))
        } else {
            err
        }
    });
    let stopped = engine.shutdown();
    let frames = collected?;
    stopped?;

    print_measure(&frames, dual);
    Ok(())
}

/// Riceve `count` frame dal motore, con un timeout per frame.
fn collect_frames(engine: &EngineHandle, count: usize) -> Result<Vec<Arc<Frame>>> {
    let rx = engine.subscribe();
    let mut frames = Vec::new();
    while frames.len() < count {
        match rx.recv_timeout(FRAME_TIMEOUT) {
            Ok(frame) => frames.push(frame),
            Err(RecvTimeoutError::Timeout) => bail!(
                "nessun frame dal motore entro {} s",
                FRAME_TIMEOUT.as_secs()
            ),
            Err(RecvTimeoutError::Disconnected) => {
                bail!("il motore si è fermato durante la misura")
            }
        }
    }
    Ok(frames)
}

/// Stampa i frame sincronizzati, le medie per canale e i picchi dello spettro dell'ultimo frame.
fn print_measure(frames: &[Arc<Frame>], dual: bool) {
    let synced = frames.iter().filter(|f| f.triggered).count();
    println!("Frame sincronizzati: {synced} su {}", frames.len());

    let last = frames.last();
    let channels = if dual { 2 } else { 1 };
    for index in 0..channels {
        // Un frame alla volta: i volt di un canale vivono solo per la sua misura.
        let ms: Vec<Measurements> = frames
            .iter()
            .filter_map(|f| channel_wave(f, index))
            .map(|w| h6022_dsp::measure(&w))
            .collect();

        println!("CH{} (media su {} frame)", index + 1, ms.len());
        let vpp = mean(&ms, |m| Some(f64::from(m.vpp)));
        let vtop = mean(&ms, |m| Some(f64::from(m.vtop)));
        let vbase = mean(&ms, |m| Some(f64::from(m.vbase)));
        let vrms = mean(&ms, |m| Some(f64::from(m.vrms)));
        let freq = mean(&ms, |m| m.frequency);
        let duty = mean(&ms, |m| m.duty_positive).map(|d| d * 100.0);
        let rise = mean(&ms, |m| m.rise_time).map(|t| t * 1e6);
        let fall = mean(&ms, |m| m.fall_time).map(|t| t * 1e6);
        println!("  vpp        {}", fmt_value(vpp, 3, "V"));
        println!("  vtop       {}", fmt_value(vtop, 3, "V"));
        println!("  vbase      {}", fmt_value(vbase, 3, "V"));
        println!("  vrms       {}", fmt_value(vrms, 3, "V"));
        println!("  frequenza  {}", fmt_value(freq, 2, "Hz"));
        println!("  duty       {}", fmt_value(duty, 1, "%"));
        println!("  salita     {}", fmt_value(rise, 3, "µs"));
        println!("  discesa    {}", fmt_value(fall, 3, "µs"));

        if let Some(wave) = last.and_then(|f| channel_wave(f, index)) {
            let spec = h6022_dsp::spectrum::spectrum(&wave, Window::FlatTop);
            println!("  picchi spettro FlatTop (ultimo frame):");
            let peaks = spec.peaks(5);
            if peaks.is_empty() {
                println!("    —");
            }
            for p in peaks {
                println!("    {:>12.1} Hz  {:.4} V", p.frequency, p.vrms);
            }
            let thd = freq.and_then(|f| spec.thd_pct(f));
            println!("  THD        {}", fmt_value(thd, 3, "%"));
        }
    }
}

/// Forma d'onda del canale `index` (0 = CH1, 1 = CH2), se presente nel frame.
fn channel_wave(frame: &Frame, index: usize) -> Option<Waveform> {
    match index {
        0 => Some(frame.ch1.volts()),
        _ => frame.ch2.as_ref().map(|c| c.volts()),
    }
}

/// Media dei valori presenti; `None` se nessuna misura ha il valore.
fn mean<F>(ms: &[Measurements], get: F) -> Option<f64>
where
    F: Fn(&Measurements) -> Option<f64>,
{
    let values: Vec<f64> = ms.iter().filter_map(get).collect();
    if values.is_empty() {
        None
    } else {
        Some(values.iter().sum::<f64>() / values.len() as f64)
    }
}

/// Valore con decimali e unità, oppure "—" se assente.
fn fmt_value(value: Option<f64>, decimals: usize, unit: &str) -> String {
    match value {
        Some(v) => format!("{v:.decimals$} {unit}"),
        None => "—".to_string(),
    }
}

fn eeprom(offset: u16, len: u16) -> Result<()> {
    if len == 0 {
        bail!("--len deve essere maggiore di zero");
    }
    let dev = Hantek6022::open().context("apertura dell'Hantek 6022")?;
    let bytes = dev.read_eeprom(offset, len)?;
    for (i, row) in bytes.chunks(16).enumerate() {
        let addr = usize::from(offset) + i * 16;
        let hex: Vec<String> = row.iter().map(|b| format!("{b:02x}")).collect();
        println!("{addr:04x}: {}", hex.join(" "));
    }
    Ok(())
}

fn mode_label(mode: ChannelMode) -> &'static str {
    match mode {
        ChannelMode::Single => "1",
        ChannelMode::Dual => "2",
    }
}

fn coupling_label(coupling: Coupling) -> &'static str {
    match coupling {
        Coupling::Ac => "AC",
        Coupling::Dc => "DC",
    }
}

fn range_label(range: VoltageRange) -> &'static str {
    match range {
        VoltageRange::V5 => "±5 V",
        VoltageRange::V2_5 => "±2,5 V",
        VoltageRange::V1 => "±1 V",
        VoltageRange::V0_5 => "±0,5 V",
    }
}
