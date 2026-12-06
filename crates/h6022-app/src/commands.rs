//! Comandi invocati dal frontend.

use std::sync::atomic::Ordering;
use std::sync::mpsc::RecvTimeoutError;
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::State;
use tauri::ipc::{Channel, InvokeResponseBody};

use h6022_core::{RunState, TriggerMode};
use h6022_view::acquisition::AcquisitionSettings;
use h6022_view::analysis::{SpectrumView, WindowName, XyView, spectrum_view, xy_view};
use h6022_view::measures::{MeasureSnapshot, snapshot};
use h6022_view::settings::ViewSettings;
use h6022_view::tools::{ToolSettings, filtered, math_trace};
use h6022_view::trace::encode_display;

use h6022_server::api::{RecordParams, RecordSummaryView, RecordingView};
use h6022_server::api_decode::{ExportParams, ExportView};
use h6022_server::decode_tools::export_view;
use h6022_server::tools::{begin_recording, record_summary_view, recording_view};

use crate::state::{AppState, current_view};

/// Intervallo minimo tra due frame inviati al display (circa 60 al secondo).
pub const DISPLAY_INTERVAL_MS: u64 = 16;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// "hardware" o "simulator".
    pub source: &'static str,
    /// Versione del firmware, per esempio 0x0210; `None` con il simulatore.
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
    /// Registrazione in corso o finita per limite, avviata dall'app o da un agente MCP.
    pub recording: Option<RecordingView>,
}

#[tauri::command]
pub fn status(state: State<'_, AppState>) -> Status {
    let config = state.engine.config();
    let stats = state.engine.stats();
    Status {
        source: state.source,
        firmware: state.firmware,
        run_state: match state.engine.state() {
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
        // `running` diventa false quando scatta un limite: il file resta aperto fino allo stop.
        recording: state
            .recorder
            .lock()
            .unwrap()
            .as_ref()
            .map(|r| recording_view(r.status())),
    }
}

#[tauri::command]
pub fn get_view(state: State<'_, AppState>) -> ViewSettings {
    current_view(&state.view, &state.engine)
}

/// Applica la vista alla configurazione del motore. Se il motore la rifiuta, la vista resta quella di prima.
#[tauri::command]
pub fn set_view(state: State<'_, AppState>, view: ViewSettings) -> Result<(), String> {
    let previous = current_view(&state.view, &state.engine);
    let mut config = state.engine.config();
    view.apply_changes(&previous, &mut config);
    state.engine.set_config(config).map_err(|e| e.to_string())?;
    *state.view.lock().unwrap() = view;
    Ok(())
}

/// `command`: "run", "stop" o "single".
#[tauri::command]
pub fn run_command(state: State<'_, AppState>, command: String) -> Result<(), String> {
    let mut previous = state.previous_mode.lock().unwrap();
    match command.as_str() {
        "run" => {
            // Il modo salvato vale solo se nessuno, per esempio un agente MCP, ha lasciato Single.
            let mut config = state.engine.config();
            if let Some(mode) = previous.take()
                && config.mode == TriggerMode::Single
            {
                config.mode = mode;
                state.engine.set_config(config).map_err(|e| e.to_string())?;
            }
            state.engine.run();
        }
        "stop" => state.engine.pause(),
        "single" => {
            let mut config = state.engine.config();
            if config.mode != TriggerMode::Single {
                *previous = Some(config.mode);
            }
            config.mode = TriggerMode::Single;
            state.engine.set_config(config).map_err(|e| e.to_string())?;
            state.engine.run();
        }
        other => return Err(format!("comando sconosciuto: {other}")),
    }
    Ok(())
}

#[tauri::command]
pub fn set_columns(state: State<'_, AppState>, columns: usize) {
    state.columns.store(columns, Ordering::Relaxed);
}

/// Avvia un thread che invia a `channel` ogni frame codificato con `h6022_view::trace::encode_display`.
#[tauri::command]
pub fn subscribe_display(state: State<'_, AppState>, channel: Channel<InvokeResponseBody>) {
    let generation = state.display_generation.fetch_add(1, Ordering::SeqCst) + 1;
    let current = state.display_generation.clone();
    let frames = state.engine.subscribe();
    let view = state.view.clone();
    let engine = state.engine.clone();
    let tools = state.tools.clone();
    let columns = state.columns.clone();
    thread::spawn(move || {
        let interval = Duration::from_millis(DISPLAY_INTERVAL_MS);
        let mut last = Instant::now() - interval;
        while current.load(Ordering::SeqCst) == generation {
            // Il timeout serve a ricontrollare la generazione; un canale chiuso vuol dire motore fermo.
            let mut frame = match frames.recv_timeout(Duration::from_millis(200)) {
                Ok(frame) => frame,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            // Solo il frame più recente.
            while let Ok(newer) = frames.try_recv() {
                frame = newer;
            }
            let wait = interval.saturating_sub(last.elapsed());
            if !wait.is_zero() {
                thread::sleep(wait);
            }
            last = Instant::now();
            let settings = current_view(&view, &engine);
            let enabled = [settings.channels[0].enabled, settings.channels[1].enabled];
            let tool = *tools.lock().unwrap();
            let frame = filtered(&frame, &tool.filter);
            let math = math_trace(&frame, tool.math, settings.channels[0].volts_per_div);
            let viewport = settings.viewport(columns.load(Ordering::Relaxed));
            let bytes = encode_display(&frame, enabled, math.as_ref(), &viewport);
            if channel.send(InvokeResponseBody::Raw(bytes)).is_err() {
                break;
            }
        }
    });
}

#[tauri::command]
pub fn get_trigger_level(state: State<'_, AppState>) -> f32 {
    state.engine.config().trigger.level
}

#[tauri::command]
pub fn set_trigger_level(state: State<'_, AppState>, volts: f32) -> Result<(), String> {
    let mut config = state.engine.config();
    config.trigger.level = volts;
    state.engine.set_config(config).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_acquisition(state: State<'_, AppState>) -> AcquisitionSettings {
    AcquisitionSettings::from_config(&state.engine.config())
}

/// Applica trigger, sonde, accoppiamento e pretrigger. Se il motore li rifiuta, resta la configurazione di prima.
#[tauri::command]
pub fn set_acquisition(
    state: State<'_, AppState>,
    settings: AcquisitionSettings,
) -> Result<(), String> {
    let mut config = state.engine.config();
    let probe = config.probe;
    settings.apply(&mut config)?;
    // La sonda cambia la portata necessaria: la vista la ricalcola, solo sui canali toccati.
    let view = current_view(&state.view, &state.engine);
    for (ch, before) in probe.into_iter().enumerate() {
        if config.probe[ch] != before {
            view.apply_range(ch, &mut config);
        }
    }
    state.engine.set_config(config).map_err(|e| e.to_string())
}

/// Misure del frame più recente; `None` se non è ancora arrivato un frame.
#[tauri::command(async)]
pub fn measurements(state: State<'_, AppState>) -> Option<MeasureSnapshot> {
    let frame = state.engine.latest_frame()?;
    let view = current_view(&state.view, &state.engine);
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
    let frame = state.engine.latest_frame()?;
    let view = current_view(&state.view, &state.engine);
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
    let frame = state.engine.latest_frame()?;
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
    let Some(frame) = state.engine.latest_frame() else {
        return Ok(None);
    };
    h6022_server::decode_tools::decode_view(&frame, params)
        .map(Some)
        .map_err(|e| e.message.to_string())
}

/// Avvia una registrazione con i parametri dello strumento MCP `start_recording`.
/// Una registrazione già finita per limite viene chiusa prima; una ancora attiva dà errore.
#[tauri::command(async)]
pub fn start_recording(
    state: State<'_, AppState>,
    params: RecordParams,
) -> Result<RecordingView, String> {
    let mut slot = state.recorder.lock().unwrap();
    begin_recording(&mut slot, &state.engine, params, None).map_err(|e| e.message.to_string())
}

/// Ferma la registrazione e restituisce il riepilogo.
#[tauri::command(async)]
pub fn stop_recording(state: State<'_, AppState>) -> Result<RecordSummaryView, String> {
    let recorder = state
        .recorder
        .lock()
        .unwrap()
        .take()
        .ok_or("nessuna registrazione attiva")?;
    recorder
        .stop()
        .map(record_summary_view)
        .map_err(|e| e.to_string())
}

/// Esporta il frame più recente in vcd o sr con i parametri dello strumento MCP `export_logic`.
#[tauri::command(async)]
pub fn export_logic(
    state: State<'_, AppState>,
    params: ExportParams,
) -> Result<ExportView, String> {
    let frame = state
        .engine
        .latest_frame()
        .ok_or("nessun frame da esportare")?;
    export_view(&frame, params, None).map_err(|e| e.message.to_string())
}

#[tauri::command]
pub fn get_tools(state: State<'_, AppState>) -> ToolSettings {
    *state.tools.lock().unwrap()
}

/// Errore se il canale del filtro o la frequenza di taglio non sono validi.
#[tauri::command]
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
    let Some(frame) = state.engine.latest_frame() else {
        return Ok(None);
    };
    let wave = match channel {
        1 => Some(frame.ch1.volts()),
        2 => frame.ch2.as_ref().map(|c| c.volts()),
        _ => return Err("canale non valido: usa 1 o 2".to_string()),
    };
    Ok(wave.map(|w| h6022_server::decode_tools::classification_view(&w)))
}

/// Salva in `$HOME/h6022-recordings` l'immagine PNG del display (tasto P) e ne restituisce il percorso.
#[tauri::command(async)]
pub fn save_png(png: Vec<u8>) -> Result<String, String> {
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("i dati ricevuti non sono un PNG".into());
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
