//! Stato condiviso dell'applicazione, gestito da Tauri.

use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex};

use h6022_core::{EngineHandle, TriggerMode};
use h6022_server::{RecorderSlot, ServerHandle};
use h6022_view::analysis::{SpectrumView, WindowName};
use h6022_view::measures::MeasureSnapshot;
use h6022_view::settings::ViewSettings;
use h6022_view::tools::ToolSettings;

/// Ultimo risultato di misure e spettro con ciò da cui dipende. Finché il frame (`sequence`) e
/// i parametri restano gli stessi, il frontend riceve la copia senza ricalcolare.
#[derive(Default)]
pub struct AnalysisCache {
    pub measures: Option<([bool; 2], MeasureSnapshot)>,
    pub spectrum: Option<([bool; 2], WindowName, SpectrumView)>,
}

pub struct AppState {
    pub analysis: Mutex<AnalysisCache>,
    pub engine: EngineHandle,
    /// "hardware" o "simulator".
    pub source: &'static str,
    /// Versione del firmware; `None` con il simulatore.
    pub firmware: Option<u16>,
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

/// Vista allineata alla configurazione del motore, che MCP e CLI possono aver cambiato. Ogni
/// lettura della vista passa da qui: display, misure e spettro vedono gli stessi canali della UI.
pub fn current_view(view: &Mutex<ViewSettings>, engine: &EngineHandle) -> ViewSettings {
    let config = engine.config();
    let mut view = view.lock().unwrap();
    *view = view.reconciled(&config);
    *view
}
