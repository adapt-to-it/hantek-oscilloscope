//! Comandi invocati dal frontend.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::ipc::{Channel, InvokeResponseBody};
#[cfg(desktop)]
use tauri::Manager;
use tauri::{AppHandle, State};

use h6022_core::hardware::HardwareSource;
use h6022_core::sim::SimulatedSource;
use h6022_core::{DeviceState, Engine, EngineConfig, RunState, TriggerMode};
use h6022_view::acquisition::AcquisitionSettings;
use h6022_view::analysis::{SpectrumView, WindowName, XyView, spectrum_view, xy_view};
use h6022_view::measures::{MeasureSnapshot, snapshot};
use h6022_view::settings::ViewSettings;
use h6022_view::tools::{ToolSettings, filtered, math_trace};
use h6022_view::trace::encode_display;

use h6022_server::api::{RecordParams, RecordSummaryView, RecordingView};
use h6022_server::api_decode::{ExportParams, ExportView};
use h6022_server::decode_tools::export_view;
use h6022_server::link_proto::{RecordStopResult, RemoteRecording};
use h6022_server::tools::{begin_recording, record_summary_view, recording_view};

use crate::remote::{self, RemoteTarget};
use crate::state::{AppState, DownloadStatus, current_view, detach, install, spawn_idle};

/// Intervallo minimo tra due frame inviati al display: circa 60 al secondo su desktop, 30 su telefono,
/// dove ogni frame passa dall'IPC della WebView e costa più del disegno.
#[cfg(desktop)]
pub const DISPLAY_INTERVAL_MS: u64 = 16;
#[cfg(mobile)]
pub const DISPLAY_INTERVAL_MS: u64 = 33;

/// Serializza gli scambi di sorgente (connessione, simulatore, riprova, scollegamento): due scambi
/// insieme lascerebbero un collegamento sostituito senza chiuderlo.
static SOURCE_SWAP: Mutex<()> = Mutex::new(());

/// Il lock non protegge dati: un panico in un cambio di sorgente non deve bloccare i successivi.
fn swap_lock() -> std::sync::MutexGuard<'static, ()> {
    SOURCE_SWAP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// "hardware", "simulator", "remote" o "none".
    pub source: String,
    /// Versione del firmware, per esempio 0x0210; `None` con il simulatore e da remoto.
    pub firmware: Option<u16>,
    /// "running", "armed" o "stopped".
    pub run_state: &'static str,
    /// "auto", "normal", "single" o "roll".
    pub trigger_mode: &'static str,
    pub frames: u64,
    pub sample_rate_hz: f64,
    pub sample_rate_measured_hz: f64,
    pub record_length: usize,
    pub server: String,
    /// Registrazione in corso o finita per limite, avviata dall'app o da un agente MCP. Da remoto
    /// è quella del server.
    pub recording: Option<RecordingView>,
    /// Collegamento al server remoto; `None` fuori dalla modalità remota.
    pub remote: Option<RemoteStatus>,
    /// Scaricamento di una registrazione dal server remoto, in corso o ultimo.
    pub download: Option<DownloadStatus>,
}

/// Stato del collegamento al server remoto.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    pub host: String,
    pub port: u16,
    /// Falso mentre il client si riconnette.
    pub connected: bool,
    /// "hardware" o "simulator" sul server.
    pub source: String,
    pub quota_used: Option<u64>,
    pub quota_total: Option<u64>,
    /// Il server era inattivo senza client e sta riavviando lo stream USB.
    pub waking: bool,
    /// L'Hantek del server non è collegato.
    pub device_missing: bool,
}

#[tauri::command]
pub fn status(state: State<'_, AppState>) -> Status {
    let engine = state.engine();
    let config = engine.config();
    let stats = engine.stats();
    let link = state.link.lock().unwrap().clone();
    let (remote, recording) = match link {
        Some(link) => {
            let link_state = link.state();
            let target = link.target();
            let remote = RemoteStatus {
                host: target.host.clone(),
                port: target.port,
                connected: link_state.connected,
                source: link_state.source.clone(),
                quota_used: link_state.quota.map(|q| q.used_bytes),
                quota_total: link_state.quota.map(|q| q.total_bytes),
                waking: link_state.waking,
                device_missing: link_state.device == DeviceState::Missing,
            };
            (Some(remote), link_state.recording.clone())
        }
        // `running` diventa false quando scatta un limite: il file resta aperto fino allo stop.
        None => (
            None,
            state
                .recorder
                .lock()
                .unwrap()
                .as_ref()
                .map(|r| recording_view(r.status())),
        ),
    };
    Status {
        source: state.source.lock().unwrap().clone(),
        firmware: *state.firmware.lock().unwrap(),
        run_state: match engine.state() {
            RunState::Running => "running",
            RunState::Armed => "armed",
            RunState::Stopped => "stopped",
        },
        trigger_mode: match config.mode {
            TriggerMode::Auto => "auto",
            TriggerMode::Normal => "normal",
            TriggerMode::Single => "single",
            TriggerMode::Roll => "roll",
        },
        frames: stats.frames,
        sample_rate_hz: config.acquisition.sample_rate.hz() as f64,
        sample_rate_measured_hz: stats.sample_rate_measured,
        record_length: config.record_length,
        server: state.server_status.lock().unwrap().clone(),
        recording,
        remote,
        download: state.download.lock().unwrap().clone(),
    }
}

#[tauri::command]
pub fn get_view(state: State<'_, AppState>) -> ViewSettings {
    let engine = state.engine();
    current_view(&state.view, &engine)
}

/// Applica la vista alla configurazione del motore. Se il motore la rifiuta, la vista resta quella di prima.
#[tauri::command(async)]
pub fn set_view(state: State<'_, AppState>, view: ViewSettings) -> Result<(), String> {
    let engine = state.engine();
    let previous = current_view(&state.view, &engine);
    let mut config = engine.config();
    view.apply_changes(&previous, &mut config);
    engine.set_config(config).map_err(|e| e.to_string())?;
    *state.view.lock().unwrap() = view;
    Ok(())
}

/// `command`: "run", "stop" o "single".
#[tauri::command(async)]
pub fn run_command(state: State<'_, AppState>, command: String) -> Result<(), String> {
    let engine = state.engine();
    let mut previous = state.previous_mode.lock().unwrap();
    match command.as_str() {
        "run" => {
            // Il modo salvato vale solo se nessuno, per esempio un agente MCP, ha lasciato Single.
            let mut config = engine.config();
            if let Some(mode) = previous.take()
                && config.mode == TriggerMode::Single
            {
                config.mode = mode;
                engine.set_config(config).map_err(|e| e.to_string())?;
            }
            engine.run();
        }
        "stop" => engine.pause(),
        "single" => {
            let mut config = engine.config();
            if config.mode != TriggerMode::Single {
                *previous = Some(config.mode);
            }
            config.mode = TriggerMode::Single;
            engine.set_config(config).map_err(|e| e.to_string())?;
            engine.run();
        }
        other => return Err(format!("unknown command: {other}")),
    }
    Ok(())
}

#[tauri::command]
pub fn set_columns(state: State<'_, AppState>, columns: usize) {
    state.columns.store(columns, Ordering::Relaxed);
}

/// La finestra è visibile o no: nascosta, il display non riceve frame, l'acquisizione continua.
#[tauri::command]
pub fn set_display_visible(state: State<'_, AppState>, visible: bool) {
    state.display_visible.store(visible, Ordering::Relaxed);
}

/// Avvia un thread che invia a `channel` ogni frame codificato con `h6022_view::trace::encode_display`.
/// Se il motore viene sostituito, il thread segue quello nuovo; si ferma solo con una generazione più recente.
#[tauri::command]
pub fn subscribe_display(state: State<'_, AppState>, channel: Channel<InvokeResponseBody>) {
    let generation = state.display_generation.fetch_add(1, Ordering::SeqCst) + 1;
    let current = state.display_generation.clone();
    let slot = state.engine.clone();
    let mut frames = slot.lock().unwrap().subscribe();
    let view = state.view.clone();
    let tools = state.tools.clone();
    let columns = state.columns.clone();
    let visible = state.display_visible.clone();
    let spawned = thread::Builder::new().name("h6022-display".into()).spawn(move || {
        let interval = Duration::from_millis(DISPLAY_INTERVAL_MS);
        let mut last = Instant::now() - interval;
        while current.load(Ordering::SeqCst) == generation {
            // Il timeout serve a ricontrollare la generazione; un canale chiuso vuol dire motore sostituito o fermo.
            let mut frame = match frames.recv_timeout(Duration::from_millis(200)) {
                Ok(frame) => frame,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    // Pausa per non girare a vuoto se il motore è fermo e non ne arriva uno nuovo.
                    thread::sleep(Duration::from_millis(50));
                    frames = slot.lock().unwrap().subscribe();
                    continue;
                }
            };
            // Solo il frame più recente.
            while let Ok(newer) = frames.try_recv() {
                frame = newer;
            }
            if !visible.load(Ordering::Relaxed) {
                continue;
            }
            let wait = interval.saturating_sub(last.elapsed());
            if !wait.is_zero() {
                thread::sleep(wait);
            }
            last = Instant::now();
            let engine = slot.lock().unwrap().clone();
            let settings = current_view(&view, &engine);
            let enabled = [settings.channels[0].enabled, settings.channels[1].enabled];
            let tool = *tools.lock().unwrap();
            let frame = filtered(&frame, &tool.filter);
            let math = math_trace(&frame, tool.math, settings.channels[0].volts_per_div);
            let viewport = settings.viewport(columns.load(Ordering::Relaxed));
            let bytes = encode_display(&frame, enabled, math.as_ref(), &viewport);
            if channel.send(display_body(bytes)).is_err() {
                break;
            }
        }
    });
    if let Err(e) = spawned {
        eprintln!("display thread: {e}");
    }
}

#[tauri::command]
pub fn get_trigger_level(state: State<'_, AppState>) -> f32 {
    state.engine().config().trigger.level
}

#[tauri::command(async)]
pub fn set_trigger_level(state: State<'_, AppState>, volts: f32) -> Result<(), String> {
    let engine = state.engine();
    let mut config = engine.config();
    config.trigger.level = volts;
    engine.set_config(config).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_acquisition(state: State<'_, AppState>) -> AcquisitionSettings {
    AcquisitionSettings::from_config(&state.engine().config())
}

/// Applica trigger, sonde, accoppiamento e pretrigger. Se il motore li rifiuta, resta la configurazione di prima.
#[tauri::command(async)]
pub fn set_acquisition(
    state: State<'_, AppState>,
    settings: AcquisitionSettings,
) -> Result<(), String> {
    let engine = state.engine();
    let mut config = engine.config();
    let probe = config.probe;
    settings.apply(&mut config)?;
    // La sonda cambia la portata necessaria: la vista la ricalcola, solo sui canali toccati.
    let view = current_view(&state.view, &engine);
    for (ch, before) in probe.into_iter().enumerate() {
        if config.probe[ch] != before {
            view.apply_range(ch, &mut config);
        }
    }
    engine.set_config(config).map_err(|e| e.to_string())
}

/// Misure del frame più recente; `None` se non è ancora arrivato un frame.
#[tauri::command(async)]
pub fn measurements(state: State<'_, AppState>) -> Option<MeasureSnapshot> {
    let engine = state.engine();
    let frame = engine.latest_frame()?;
    let view = current_view(&state.view, &engine);
    let enabled = [view.channels[0].enabled, view.channels[1].enabled];
    if let Some((on, cached)) = &state.analysis.lock().unwrap().measures
        && *on == enabled
        && cached.sequence == frame.sequence
    {
        return Some(cached.clone());
    }
    let fresh = snapshot(&frame, enabled);
    state.analysis.lock().unwrap().measures = Some((enabled, fresh.clone()));
    Some(fresh)
}

/// Bin massimi dello spettro inviati al frontend.
pub const SPECTRUM_BINS: usize = 2048;
/// Punti massimi del grafico XY.
pub const XY_POINTS: usize = 4096;

#[tauri::command(async)]
pub fn spectrum(state: State<'_, AppState>, window: WindowName) -> Option<SpectrumView> {
    let engine = state.engine();
    let frame = engine.latest_frame()?;
    let view = current_view(&state.view, &engine);
    let enabled = [view.channels[0].enabled, view.channels[1].enabled];
    if let Some((on, win, cached)) = &state.analysis.lock().unwrap().spectrum
        && *on == enabled
        && *win == window
        && cached.sequence == frame.sequence
    {
        return Some(cached.clone());
    }
    let fresh = spectrum_view(&frame, enabled, window, SPECTRUM_BINS);
    state.analysis.lock().unwrap().spectrum = Some((enabled, window, fresh.clone()));
    Some(fresh)
}

#[tauri::command(async)]
pub fn xy(state: State<'_, AppState>) -> Option<XyView> {
    let frame = state.engine().latest_frame()?;
    Some(xy_view(&frame, XY_POINTS))
}

/// Vista iniziale scelta con `H6022_MODE` (`time`, `spectrum`, `xy`); serve alle catture automatiche.
#[tauri::command]
pub fn initial_mode() -> Option<String> {
    std::env::var("H6022_MODE")
        .ok()
        .filter(|m| matches!(m.as_str(), "time" | "spectrum" | "xy"))
}

/// Decodifica il frame più recente con i parametri dello strumento MCP `decode`.
/// `None` se non è ancora arrivato un frame; errore se i parametri non sono validi.
#[tauri::command(async)]
pub fn decode(
    state: State<'_, AppState>,
    params: h6022_server::api_decode::DecodeParams,
) -> Result<Option<h6022_server::api_decode::DecodeView>, String> {
    let Some(frame) = state.engine().latest_frame() else {
        return Ok(None);
    };
    h6022_server::decode_tools::decode_view(&frame, params)
        .map(Some)
        .map_err(|e| e.message.to_string())
}

/// Avvia una registrazione con i parametri dello strumento MCP `start_recording`.
/// Da remoto la registrazione va sul server; il file arriva qui al termine di `stop_recording`.
/// Una registrazione già finita per limite viene chiusa prima; una ancora attiva dà errore.
#[tauri::command(async)]
pub fn start_recording(
    app: AppHandle,
    state: State<'_, AppState>,
    params: RecordParams,
) -> Result<RecordingView, String> {
    // Il lock non resta tenuto durante la chiamata al server: si prende l'`Arc` e si rilascia.
    let link = state.link.lock().unwrap().clone();
    if let Some(link) = link {
        let dest = local_destination(&app, &params.path)?;
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let remote_params = RecordParams {
            path: remote_name(&params.path, millis),
            format: params.format,
            max_frames: params.max_frames,
            max_seconds: params.max_seconds,
        };
        let view = link.record_start(remote_params)?;
        *state.pending_download.lock().unwrap() = Some(dest);
        return Ok(view);
    }
    let engine = state.engine();
    let mut slot = state.recorder.lock().unwrap();
    begin_recording(&mut slot, &engine, params, None).map_err(|e| e.message.to_string())
}

/// Ferma la registrazione e restituisce il riepilogo. Da remoto il file scende in locale in background.
#[tauri::command(async)]
pub fn stop_recording(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<RecordSummaryView, String> {
    let link = state.link.lock().unwrap().clone();
    if let Some(link) = link {
        let target = link.target().clone();
        let stop = link.record_stop()?;
        return finish_remote_recording(&app, &state, target, stop);
    }
    let recorder = state
        .recorder
        .lock()
        .unwrap()
        .take()
        .ok_or("no active recording")?;
    recorder
        .stop()
        .map(record_summary_view)
        .map_err(|e| e.to_string())
}

/// Scarica in background la registrazione finita sul server, poi cancella la copia sul server se
/// `keep_copy` è falso. Lo stato del download è in `AppState::download`.
fn finish_remote_recording(
    app: &AppHandle,
    state: &AppState,
    target: RemoteTarget,
    stop: RecordStopResult,
) -> Result<RecordSummaryView, String> {
    let pending = state.pending_download.lock().unwrap().take();
    let dest = match pending {
        Some(dest) => dest,
        None => download_dir(app)?.join(&stop.name),
    };
    let keep = *state.keep_copy.lock().unwrap();
    let RecordStopResult {
        mut summary,
        name,
        bytes,
        sha256,
    } = stop;
    // L'utente vede il file sul suo computer, non il nome temporaneo sul server.
    summary.path = dest.display().to_string();
    let download = state.download.clone();
    set_download(&download, &name, 0, bytes, 1, None);
    thread::spawn(move || {
        let slot = download.clone();
        let progress_name = name.clone();
        let progress = move |done: u64, total: u64, attempt: u32| {
            set_download(&slot, &progress_name, done, total, attempt, None);
        };
        let outcome = remote::download(&target, &name, &dest, Some(sha256.as_str()), &progress)
            .and_then(|_| {
                // Metadati accanto al file, come per le registrazioni locali: `<file>.json`.
                let sidecar = format!("{name}.json");
                let mut sidecar_dest = dest.clone().into_os_string();
                sidecar_dest.push(".json");
                let has_sidecar =
                    remote::download(&target, &sidecar, sidecar_dest.as_ref(), None, &|_, _, _| {})
                        .is_ok();
                if keep {
                    return Ok(());
                }
                if has_sidecar {
                    remote::delete_recording(&target, &sidecar)?;
                }
                remote::delete_recording(&target, &name)
            });
        match outcome {
            Ok(()) => {
                set_download(&download, &name, bytes, bytes, 1, None);
                // Il 100 % resta visibile per poco, poi il badge sparisce.
                thread::sleep(DOWNLOAD_BADGE_HOLD);
                clear_finished_download(&download);
            }
            Err(e) => {
                let mut guard = download.lock().unwrap();
                if let Some(status) = guard.as_mut() {
                    status.error = Some(e);
                }
            }
        }
    });
    Ok(summary)
}

/// Esporta il frame più recente in vcd o sr con i parametri dello strumento MCP `export_logic`.
#[tauri::command(async)]
pub fn export_logic(
    state: State<'_, AppState>,
    params: ExportParams,
) -> Result<ExportView, String> {
    let frame = state.engine().latest_frame().ok_or("no frame to export")?;
    export_view(&frame, params, None).map_err(|e| e.message.to_string())
}

#[tauri::command]
pub fn get_tools(state: State<'_, AppState>) -> ToolSettings {
    *state.tools.lock().unwrap()
}

/// Errore se il canale del filtro o la frequenza di taglio non sono validi.
#[tauri::command(async)]
pub fn set_tools(state: State<'_, AppState>, tools: ToolSettings) -> Result<(), String> {
    tools.validate()?;
    *state.tools.lock().unwrap() = tools;
    Ok(())
}

/// Classifica un canale (1 o 2) del frame più recente. `None` se non c'è un frame o il canale manca.
#[tauri::command(async)]
pub fn classify(
    state: State<'_, AppState>,
    channel: u8,
) -> Result<Option<h6022_server::api_decode::ClassificationView>, String> {
    let Some(frame) = state.engine().latest_frame() else {
        return Ok(None);
    };
    let wave = match channel {
        1 => Some(frame.ch1.volts()),
        2 => frame.ch2.as_ref().map(|c| c.volts()),
        _ => return Err("invalid channel: use 1 or 2".to_string()),
    };
    Ok(wave.map(|w| h6022_server::decode_tools::classification_view(&w)))
}

/// Salva in `$HOME/h6022-recordings` l'immagine PNG del display (tasto P) e ne restituisce il percorso.
#[tauri::command(async)]
pub fn save_png(png: Vec<u8>) -> Result<String, String> {
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("the received data is not a PNG".into());
    }
    let dir = h6022_record::recordings_dir().map_err(|e| e.to_string())?;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = dir.join(format!("h6022-display-{secs}.png"));
    std::fs::write(&path, &png).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

/// Sostituisce il motore con il simulatore. Se non parte, resta il motore senza sorgente.
/// Refuse se una registrazione è in corso.
#[tauri::command(async)]
pub fn use_simulator(state: State<'_, AppState>) -> Result<(), String> {
    let _swap = swap_lock();
    ensure_not_recording(&state)?;
    let config = state.engine().config();
    detach(&state);
    *state.previous_mode.lock().unwrap() = None;
    match Engine::start(Box::new(SimulatedSource::bench_default()), config) {
        Ok(engine) => {
            install(&state, engine, None, "simulator", None);
            Ok(())
        }
        Err(e) => {
            install_idle(&state, config);
            Err(e.to_string())
        }
    }
}

/// Riprova ad aprire il dispositivo. Se non risponde, lo stato resta com'è e torna l'errore.
/// Refuse se una registrazione è in corso.
#[tauri::command(async)]
pub fn retry_device(state: State<'_, AppState>) -> Result<(), String> {
    let _swap = swap_lock();
    ensure_not_recording(&state)?;
    let source = HardwareSource::open().map_err(|e| e.to_string())?;
    let firmware = source.firmware_version();
    let config = state.engine().config();
    detach(&state);
    *state.previous_mode.lock().unwrap() = None;
    match Engine::start(Box::new(source), config) {
        Ok(engine) => {
            install(&state, engine, None, "hardware", Some(firmware));
            Ok(())
        }
        Err(e) => {
            install_idle(&state, config);
            Err(e.to_string())
        }
    }
}

const LOCAL_NETWORK_DENIED: &str =
    "local network access denied: allow Nearby devices for this app in the Android settings";

/// Su Android 17 e successivi chiede il permesso di rete locale prima di collegare un server remoto;
/// `localhost` e 127.0.0.0/8 non ne hanno bisogno. Altrove è sempre concesso.
#[cfg(target_os = "android")]
fn local_network_allowed(host: &str) -> bool {
    let loopback = host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    loopback || crate::usb_android::local_network_granted()
}

#[cfg(not(target_os = "android"))]
fn local_network_allowed(_host: &str) -> bool {
    true
}

/// Collega il server remoto e ne usa il motore. Se il collegamento fallisce, lo stato non cambia.
/// Refuse se una registrazione è in corso; il collegamento sostituito viene chiuso.
#[tauri::command(async)]
pub fn connect_remote(
    state: State<'_, AppState>,
    host: String,
    port: u16,
    token: Option<String>,
    keep_copy: bool,
) -> Result<(), String> {
    let target = RemoteTarget {
        host,
        port,
        token: token.filter(|t| !t.is_empty()),
    };
    let _swap = swap_lock();
    ensure_not_recording(&state)?;
    let allowed = local_network_allowed(&target.host);
    let link = remote::connect(&target).map_err(|e| {
        if !allowed && e == remote::UNREACHABLE {
            LOCAL_NETWORK_DENIED.to_string()
        } else {
            e
        }
    })?;
    let link = Arc::new(link);
    let engine = link.engine();
    detach(&state);
    *state.previous_mode.lock().unwrap() = None;
    *state.keep_copy.lock().unwrap() = keep_copy;
    install(&state, engine.clone(), Some(link), "remote", None);
    // La profondità di memoria è un limite di questa app: vale anche per il motore remoto, che
    // altrimenti manderebbe frame grandi finché l'utente non cambia la base dei tempi.
    let view = current_view(&state.view, &engine);
    let mut config = engine.config();
    // Il collegamento è già in uso: se il server rifiuta, resta la sua configurazione.
    if view.limit_record(&mut config)
        && let Err(e) = engine.set_config(config)
    {
        eprintln!("link: memory depth not applied: {e}");
    }
    Ok(())
}

/// Chiude il collegamento remoto: resta il motore senza sorgente.
/// Refuse se una registrazione è in corso.
#[tauri::command(async)]
pub fn disconnect_remote(state: State<'_, AppState>) -> Result<(), String> {
    let _swap = swap_lock();
    ensure_not_recording(&state)?;
    let config = state.engine().config();
    detach(&state);
    *state.previous_mode.lock().unwrap() = None;
    install_idle(&state, config);
    clear_finished_download(&state.download);
    Ok(())
}

/// Elenco delle registrazioni sul server remoto.
#[tauri::command(async)]
pub fn remote_recordings(state: State<'_, AppState>) -> Result<Vec<RemoteRecording>, String> {
    let target = remote_target(&state)?;
    remote::list_recordings(&target)
}

/// Scarica una registrazione del server nella cartella Download e ne restituisce il percorso.
#[tauri::command(async)]
pub fn download_recording(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<String, String> {
    let target = remote_target(&state)?;
    let dest = download_dir(&app)?.join(&name);
    remote::download(&target, &name, &dest, None, &|_, _, _| {})?;
    Ok(dest.display().to_string())
}

/// Cancella una registrazione sul server remoto.
#[tauri::command(async)]
pub fn delete_recording(state: State<'_, AppState>, name: String) -> Result<(), String> {
    let target = remote_target(&state)?;
    remote::delete_recording(&target, &name)
}

/// Motore senza sorgente con la configurazione data: non pubblica frame.
fn install_idle(state: &AppState, config: EngineConfig) {
    install(state, spawn_idle(config), None, "none", None);
}

/// Errore se una registrazione, locale o remota, è in corso: va fermata prima di cambiare sorgente.
fn ensure_not_recording(state: &AppState) -> Result<(), String> {
    let local = state.recorder.lock().unwrap().is_some();
    let link = state.link.lock().unwrap().clone();
    let remote = link.is_some_and(|l| l.state().recording.is_some());
    if local || remote {
        return Err("stop the recording first".to_string());
    }
    Ok(())
}

/// Corpo del messaggio di un frame del display. Tauri consegna con un eval diretto il JSON sotto 8 KB e
/// il binario sotto 1 KB; sopra passa da una fetch, che sul telefono costa quanto il disegno. Il frame
/// va quindi come stringa base64 finché ci sta, altrimenti in binario.
fn display_body(bytes: Vec<u8>) -> InvokeResponseBody {
    use base64::Engine as _;
    /// Soglia del JSON consegnato direttamente in tauri/src/ipc/channel.rs.
    const DIRECT_JSON_MAX: usize = 8192;
    if bytes.len().div_ceil(3) * 4 + 2 < DIRECT_JSON_MAX {
        let text = base64::engine::general_purpose::STANDARD.encode(&bytes);
        InvokeResponseBody::Json(format!("\"{text}\""))
    } else {
        InvokeResponseBody::Raw(bytes)
    }
}

fn remote_target(state: &AppState) -> Result<RemoteTarget, String> {
    let link = state.link.lock().unwrap().clone();
    link.map(|l| l.target().clone())
        .ok_or_else(|| "no remote server connected".to_string())
}

/// Cartella Download su desktop. Su telefono quella delle registrazioni: Download/h6022-recordings, o la
/// cartella dati dell'app se Download non è scrivibile.
#[cfg(desktop)]
fn download_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().download_dir().map_err(|e| e.to_string())
}

#[cfg(mobile)]
fn download_dir(_app: &AppHandle) -> Result<PathBuf, String> {
    h6022_record::recordings_dir().map_err(|e| e.to_string())
}

/// Cartella locale dove arriva la registrazione: il percorso scelto, relativo alla cartella Download.
fn local_destination(app: &AppHandle, path: &str) -> Result<PathBuf, String> {
    let path = Path::new(path);
    if path.file_name().is_none() {
        return Err("invalid recording path".to_string());
    }
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    Ok(download_dir(app)?.join(path))
}

/// Nome sul server per una registrazione dell'app: millisecondi Unix ed estensione del file scelto.
fn remote_name(path: &str, millis: u128) -> String {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("csv");
    format!("app-{millis}.{ext}")
}

/// Per quanto resta il badge dopo un download riuscito.
const DOWNLOAD_BADGE_HOLD: Duration = Duration::from_secs(4);

/// Toglie il badge di un download finito o fallito; uno in corso resta.
fn clear_finished_download(slot: &Mutex<Option<DownloadStatus>>) {
    let mut guard = slot.lock().unwrap();
    if guard
        .as_ref()
        .is_some_and(|d| d.error.is_some() || d.done >= d.total)
    {
        *guard = None;
    }
}

fn set_download(
    slot: &Mutex<Option<DownloadStatus>>,
    name: &str,
    done: u64,
    total: u64,
    attempt: u32,
    error: Option<String>,
) {
    *slot.lock().unwrap() = Some(DownloadStatus {
        name: name.to_string(),
        done,
        total,
        attempt,
        error,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(source: &str, remote: Option<RemoteStatus>) -> Status {
        Status {
            source: source.to_string(),
            firmware: None,
            run_state: "stopped",
            trigger_mode: "auto",
            frames: 0,
            sample_rate_hz: 0.0,
            sample_rate_measured_hz: 0.0,
            record_length: 0,
            server: String::new(),
            recording: None,
            remote,
            download: None,
        }
    }

    #[test]
    fn badge_del_download_sparisce_solo_a_download_finito_o_fallito() {
        let slot = Mutex::new(None);
        set_download(&slot, "a.npy", 10, 100, 1, None);
        clear_finished_download(&slot);
        assert!(slot.lock().unwrap().is_some(), "in corso: resta");
        set_download(&slot, "a.npy", 100, 100, 1, None);
        clear_finished_download(&slot);
        assert!(slot.lock().unwrap().is_none(), "finito: sparisce");
        set_download(&slot, "a.npy", 10, 100, 1, Some("collegamento perso".into()));
        clear_finished_download(&slot);
        assert!(slot.lock().unwrap().is_none(), "fallito: sparisce");
    }

    #[test]
    fn status_senza_sorgente_ha_remote_nullo() {
        let json = serde_json::to_value(status("none", None)).unwrap();
        assert_eq!(json["source"], "none");
        assert!(json["remote"].is_null());
        assert!(json["download"].is_null());
        assert!(json.get("sampleRateHz").is_some());
        assert!(json.get("sample_rate_hz").is_none());
    }

    #[test]
    fn status_remoto_ha_chiavi_camel_case() {
        let remote = RemoteStatus {
            host: "192.168.1.20".to_string(),
            port: 6022,
            connected: true,
            source: "hardware".to_string(),
            quota_used: Some(1024),
            quota_total: None,
            waking: false,
            device_missing: false,
        };
        let json = serde_json::to_value(status("remote", Some(remote))).unwrap();
        assert_eq!(json["source"], "remote");
        assert_eq!(json["remote"]["host"], "192.168.1.20");
        assert_eq!(json["remote"]["connected"], true);
        assert_eq!(json["remote"]["quotaUsed"], 1024);
        assert!(json["remote"]["quotaTotal"].is_null());
        assert!(json["remote"].get("quota_used").is_none());
    }

    #[test]
    fn frame_piccolo_va_in_base64_grande_in_binario() {
        use base64::Engine as _;
        // 391 colonne, CH1, CH2 e M: il caso del telefono, sotto la soglia del JSON diretto.
        let piccolo = vec![7u8; 36 + 3 * (8 + 391 * 4)];
        match display_body(piccolo.clone()) {
            InvokeResponseBody::Json(text) => {
                assert!(text.len() < 8192);
                let inner = text.trim_matches('"');
                let back = base64::engine::general_purpose::STANDARD.decode(inner).unwrap();
                assert_eq!(back, piccolo);
            }
            InvokeResponseBody::Raw(_) => panic!("atteso JSON"),
        }
        let grande = vec![7u8; 6200];
        assert!(matches!(display_body(grande), InvokeResponseBody::Raw(_)));
    }
}
