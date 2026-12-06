//! Client di un server h6022 in LAN: motore remoto via `/link`, file via `/recordings`.

use std::path::Path;

use h6022_core::EngineHandle;
use h6022_server::api::{RecordParams, RecordingView};
use h6022_server::link_proto::{Quota, RecordStopResult, RemoteRecording};

/// Indirizzo e token di un server remoto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTarget {
    pub host: String,
    pub port: u16,
    pub token: Option<String>,
}

/// Stato del collegamento letto dai comandi.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkState {
    /// Falso mentre il client si riconnette.
    pub connected: bool,
    /// "hardware" o "simulator" sul server.
    pub source: String,
    pub version: String,
    pub recording: Option<RecordingView>,
    pub quota: Option<Quota>,
}

/// Collegamento attivo. Si riconnette da solo finché non viene chiuso.
pub struct RemoteLink {
    // campi privati: a cura dell'implementazione
}

/// Verifica `/health` (token, versione), apre `/link`, attende `Hello` e avvia il thread del link.
pub fn connect(target: &RemoteTarget) -> Result<RemoteLink, String> {
    todo!()
}

impl RemoteLink {
    pub fn target(&self) -> &RemoteTarget {
        todo!()
    }

    /// Handle pilotato dal link: lo stesso per tutta la vita del collegamento.
    pub fn engine(&self) -> EngineHandle {
        todo!()
    }

    pub fn state(&self) -> LinkState {
        todo!()
    }

    pub fn record_start(&self, params: RecordParams) -> Result<RecordingView, String> {
        todo!()
    }

    pub fn record_stop(&self) -> Result<RecordStopResult, String> {
        todo!()
    }

    /// Chiude il link e l'handle (`EngineDriver::close`).
    pub fn close(self) {
        todo!()
    }
}

pub fn list_recordings(target: &RemoteTarget) -> Result<Vec<RemoteRecording>, String> {
    todo!()
}

/// Scarica `name` in `dest`, riprendendo da `dest` + ".part" se esiste. Controlla lo SHA-256
/// se indicato. `progress(scaricati, totali)`. Restituisce i byte del file.
pub fn download(
    target: &RemoteTarget,
    name: &str,
    dest: &Path,
    sha256: Option<&str>,
    progress: &dyn Fn(u64, u64),
) -> Result<u64, String> {
    todo!()
}

pub fn delete_recording(target: &RemoteTarget, name: &str) -> Result<(), String> {
    todo!()
}
