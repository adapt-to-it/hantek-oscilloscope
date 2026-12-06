//! Stato condiviso dell'applicazione, gestito da Tauri.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex};

use h6022_core::{EngineDriver, EngineHandle, TriggerMode};
use h6022_server::{RecorderSlot, ServerConfig, ServerHandle, spawn_with};
use h6022_view::analysis::{SpectrumView, WindowName};
use h6022_view::measures::MeasureSnapshot;
use h6022_view::settings::ViewSettings;
use h6022_view::tools::ToolSettings;
use serde::Serialize;

use crate::remote::RemoteLink;

/// Ultimo risultato di misure e spettro con ciò da cui dipende. Finché il frame (`sequence`) e
/// i parametri restano gli stessi, il frontend riceve la copia senza ricalcolare.
#[derive(Default)]
pub struct AnalysisCache {
    pub measures: Option<([bool; 2], MeasureSnapshot)>,
    pub spectrum: Option<([bool; 2], WindowName, SpectrumView)>,
}

/// Scaricamento di una registrazione dal server remoto, in corso o ultimo. `done` e `total` in byte.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadStatus {
    pub name: String,
    pub done: u64,
    pub total: u64,
    pub error: Option<String>,
}

pub struct AppState {
    pub analysis: Mutex<AnalysisCache>,
    /// Motore in uso: locale, remoto o quello senza sorgente. Si sostituisce con `install`.
    pub engine: Arc<Mutex<EngineHandle>>,
    /// Driver del motore senza sorgente: lo tiene vivo, non pubblica mai frame.
    pub idle: Mutex<Option<EngineDriver>>,
    /// Collegamento al server remoto, presente solo in modalità remota.
    pub link: Mutex<Option<RemoteLink>>,
    /// "hardware", "simulator", "remote" o "none".
    pub source: Mutex<String>,
    /// Versione del firmware; `None` con il simulatore o da remoto.
    pub firmware: Mutex<Option<u16>>,
    /// Porta del server MCP locale.
    pub port: u16,
    /// `false` con `--no-server`: il server MCP non parte mai.
    pub with_server: bool,
    /// Copia sul server dopo lo scaricamento, scelta alla connessione.
    pub keep_copy: Mutex<bool>,
    /// Scaricamento in corso o ultimo.
    pub download: Arc<Mutex<Option<DownloadStatus>>>,
    /// Destinazione locale della registrazione remota in corso.
    pub pending_download: Mutex<Option<PathBuf>>,
    pub view: Arc<Mutex<ViewSettings>>,
    /// Filtro e traccia matematica applicati al display.
    pub tools: Arc<Mutex<ToolSettings>>,
    /// Colonne del display chieste dal frontend.
    pub columns: Arc<AtomicUsize>,
    /// Cresce a ogni `subscribe_display`: il thread di invio di una sottoscrizione vecchia si ferma.
    pub display_generation: Arc<AtomicU64>,
    /// Modo di trigger da ripristinare con Run dopo un Single.
    pub previous_mode: Mutex<Option<TriggerMode>>,
    pub server: Mutex<Option<ServerHandle>>,
    /// Indirizzo MCP o motivo per cui il server non è partito.
    pub server_status: Mutex<String>,
    /// Registrazione in corso, condivisa con il server MCP: la vede e la ferma chiunque, da
    /// frontend o da agente. Resta qui anche dopo un limite raggiunto, fino a `stop_recording`.
    pub recorder: RecorderSlot,
}

impl AppState {
    /// Motore in uso. È un handle clonato: il lock non resta tenuto dal chiamante.
    pub fn engine(&self) -> EngineHandle {
        self.engine.lock().unwrap().clone()
    }
}

/// Vista allineata alla configurazione del motore, che MCP e CLI possono aver cambiato. Ogni
/// lettura della vista passa da qui: display, misure e spettro vedono gli stessi canali della UI.
pub fn current_view(view: &Mutex<ViewSettings>, engine: &EngineHandle) -> ViewSettings {
    let config = engine.config();
    let mut view = view.lock().unwrap();
    *view = view.reconciled(&config);
    *view
}

/// Ferma la registrazione locale e il server MCP, chiude il collegamento e il motore in uso.
pub fn detach(state: &AppState) {
    if let Some(recorder) = state.recorder.lock().unwrap().take() {
        let _ = recorder.stop();
    }
    if let Some(server) = state.server.lock().unwrap().take() {
        server.shutdown();
    }
    if let Some(link) = state.link.lock().unwrap().take() {
        link.close();
    }
    let _ = state.engine.lock().unwrap().shutdown();
    *state.idle.lock().unwrap() = None;
}

/// Installa il motore nuovo e la sorgente, poi riavvia il server MCP se la sorgente è locale.
/// Chiamare dopo `detach`.
pub fn install(
    state: &AppState,
    engine: EngineHandle,
    idle: Option<EngineDriver>,
    link: Option<RemoteLink>,
    source: &str,
    firmware: Option<u16>,
) {
    *state.engine.lock().unwrap() = engine;
    *state.idle.lock().unwrap() = idle;
    *state.link.lock().unwrap() = link;
    *state.source.lock().unwrap() = source.to_string();
    *state.firmware.lock().unwrap() = firmware;
    start_server(state);
}

/// Avvia il server MCP sul motore attuale. Con sorgente remota o senza sorgente resta spento.
pub fn start_server(state: &AppState) {
    let source = state.source.lock().unwrap().clone();
    if !state.with_server {
        set_server_status(state, "MCP disattivato");
        return;
    }
    let name: &'static str = match source.as_str() {
        "hardware" => "hardware",
        "simulator" => "simulator",
        "remote" => {
            set_server_status(state, "MCP disattivato in modalità remota");
            return;
        }
        _ => {
            set_server_status(state, "MCP disattivato: nessuna sorgente");
            return;
        }
    };
    let config = ServerConfig {
        addr: SocketAddr::from(([127, 0, 0, 1], state.port)),
        remote: None,
    };
    let status = match spawn_with(
        state.engine.lock().unwrap().clone(),
        name,
        config,
        state.recorder.clone(),
    ) {
        Ok(server) => {
            let status = format!("MCP http://{}/mcp", server.addr());
            *state.server.lock().unwrap() = Some(server);
            status
        }
        Err(e) => format!("MCP non avviato: {e}"),
    };
    set_server_status(state, &status);
}

fn set_server_status(state: &AppState, status: &str) {
    *state.server_status.lock().unwrap() = status.to_string();
}
