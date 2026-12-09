//! Stato condiviso dell'applicazione, gestito da Tauri.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use h6022_core::{
    DeviceState, DriverCommand, Engine, EngineConfig, EngineHandle, EngineStats, RunState,
    TriggerMode,
};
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
    /// Tentativo in corso, da 1: dopo una connessione caduta lo scaricamento riprende.
    pub attempt: u32,
    pub error: Option<String>,
}

pub struct AppState {
    pub analysis: Mutex<AnalysisCache>,
    /// Motore in uso: locale, remoto o quello senza sorgente. Si sostituisce con `install`.
    pub engine: Arc<Mutex<EngineHandle>>,
    /// Collegamento al server remoto, presente solo in modalità remota. Il lock non si tiene
    /// durante le chiamate bloccanti: si clona l'`Arc`.
    pub link: Mutex<Option<Arc<RemoteLink>>>,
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
    /// Falso con la finestra nascosta (app in background): il thread del display scarta i frame invece di inviarli.
    pub display_visible: Arc<AtomicBool>,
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

/// Motore senza sorgente con la configurazione data: non pubblica frame. Un thread legge i
/// comandi del driver, altrimenti `set_config` resterebbe in attesa di una risposta mai arrivata.
pub fn spawn_idle(config: EngineConfig) -> EngineHandle {
    let (engine, driver) = Engine::driven(config);
    thread::spawn(move || {
        loop {
            match driver.recv_timeout(Duration::from_millis(500)) {
                Some(DriverCommand::SetConfig(config, reply)) => {
                    driver.update(
                        config,
                        RunState::Stopped,
                        DeviceState::Connected,
                        EngineStats::default(),
                    );
                    let _ = reply.send(Ok(()));
                }
                // Senza sorgente non c'è acquisizione: avvio e pausa non fanno nulla.
                Some(DriverCommand::Run | DriverCommand::Pause) | None => {}
                Some(DriverCommand::Shutdown) => {
                    driver.close();
                    break;
                }
            }
        }
    });
    engine
}

/// Ferma la registrazione locale e il server MCP, chiude il collegamento e il motore in uso.
/// I lock servono solo a togliere i valori: le chiamate bloccanti avvengono a lock rilasciati.
pub fn detach(state: &AppState) {
    let recorder = state.recorder.lock().unwrap().take();
    let server = state.server.lock().unwrap().take();
    let link = state.link.lock().unwrap().take();
    let engine = state.engine();
    if let Some(recorder) = recorder {
        let _ = recorder.stop();
    }
    if let Some(server) = server {
        server.shutdown();
    }
    if let Some(link) = link {
        link.close();
    }
    let _ = engine.shutdown();
}

/// Installa il motore nuovo, il collegamento remoto se c'è e la sorgente, poi riavvia il server
/// MCP se la sorgente è locale. Chiamare dopo `detach`.
pub fn install(
    state: &AppState,
    engine: EngineHandle,
    link: Option<Arc<RemoteLink>>,
    source: &str,
    firmware: Option<u16>,
) {
    *state.engine.lock().unwrap() = engine;
    *state.link.lock().unwrap() = link;
    *state.source.lock().unwrap() = source.to_string();
    *state.firmware.lock().unwrap() = firmware;
    start_server(state);
}

/// Avvia il server MCP sul motore attuale. Con sorgente remota o senza sorgente resta spento.
pub fn start_server(state: &AppState) {
    let source = state.source.lock().unwrap().clone();
    if !state.with_server {
        set_server_status(state, "MCP disabled");
        return;
    }
    let name: &'static str = match source.as_str() {
        "hardware" => "hardware",
        "simulator" => "simulator",
        "remote" => {
            set_server_status(state, "MCP disabled in remote mode");
            return;
        }
        _ => {
            set_server_status(state, "MCP disabled: no source");
            return;
        }
    };
    let config = ServerConfig {
        addr: SocketAddr::from(([127, 0, 0, 1], state.port)),
        remote: None,
    };
    let engine = state.engine();
    let status = match spawn_with(engine, name, config, state.recorder.clone()) {
        Ok(server) => {
            let status = format!("MCP http://{}/mcp", server.addr());
            *state.server.lock().unwrap() = Some(server);
            status
        }
        Err(e) => format!("MCP not started: {e}"),
    };
    set_server_status(state, &status);
}

fn set_server_status(state: &AppState, status: &str) {
    *state.server_status.lock().unwrap() = status.to_string();
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use h6022_view::settings::ViewSettings;

    use super::*;

    #[test]
    fn senza_sorgente_set_config_risponde_subito() {
        let engine = spawn_idle(ViewSettings::default().initial_config());
        let mut config = engine.config();
        config.trigger.level = 1.25;
        let worker = engine.clone();
        let (done, answer) = mpsc::channel();
        thread::spawn(move || {
            let _ = done.send(worker.set_config(config));
        });
        let result = answer
            .recv_timeout(Duration::from_secs(1))
            .expect("set_config non risponde entro 1 s");
        assert!(result.is_ok());
        assert_eq!(engine.config().trigger.level, 1.25);
        let _ = engine.shutdown();
    }
}
