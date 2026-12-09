//! Protocollo di `/link`: l'app guida da remoto il motore del server.
//!
//! Messaggi testo JSON (`ClientMsg`, `ServerMsg`). Messaggi binari dal server: un frame per
//! messaggio, `[meta_len u32 LE][FrameMeta JSON][frame come /ws ?format=u8]` (vedi `link`).
//! Alla connessione il server manda `Hello`, poi `Status` a ogni cambiamento.

use h6022_core::{DeviceState, EngineConfig, EngineStats, RunState};
use serde::{Deserialize, Serialize};

use crate::api::{RecordParams, RecordSummaryView, RecordingView};

/// Versione del protocollo: cambia solo con modifiche incompatibili.
pub const LINK_PROTOCOL: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    SetConfig {
        id: u64,
        config: EngineConfig,
    },
    Run,
    Pause,
    /// `params.path` è relativo alla cartella delle registrazioni del server.
    RecordStart {
        id: u64,
        params: RecordParams,
    },
    RecordStop {
        id: u64,
    },
    /// Frame ricevuto, e con lui tutti i precedenti. Dal primo `FrameAck` il server tiene in
    /// viaggio al massimo due frame non confermati: su un collegamento lento calano i frame al
    /// secondo, non si accumula ritardo. Un server senza questo messaggio lo ignora.
    FrameAck {
        sequence: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    Hello {
        /// Versione di h6022 sul server.
        version: String,
        protocol: u32,
        /// "hardware" o "simulator".
        source: String,
        status: LinkStatus,
    },
    Status {
        status: LinkStatus,
    },
    /// Risposta a un messaggio con `id`. `error` presente se è fallito. `result`:
    /// SetConfig → null, RecordStart → `RecordingView`, RecordStop → `RecordStopResult`.
    Reply {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(default)]
        result: serde_json::Value,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkStatus {
    pub config: EngineConfig,
    pub state: RunState,
    pub stats: EngineStats,
    /// Registrazione in corso sul server, avviata dal link o da un agente MCP.
    pub recording: Option<RecordingView>,
    /// Quota della cartella delle registrazioni; `None` fuori dalla modalità LAN.
    pub quota: Option<Quota>,
    /// Server inattivo senza client (`serve --idle-after`): lo stream USB sta ripartendo.
    /// Assente nei server precedenti alla 0.2.14.
    #[serde(default)]
    pub idle: bool,
    /// `missing` finché l'Hantek del server non è collegato. Assente nei server precedenti
    /// alla 0.2.16, che terminano senza dispositivo: lì vale `connected`.
    #[serde(default)]
    pub device: DeviceState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quota {
    pub used_bytes: u64,
    pub total_bytes: u64,
}

/// Esito di `RecordStop`: il file resta sul server finché il client non lo cancella.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordStopResult {
    pub summary: RecordSummaryView,
    /// Nome del file nella cartella delle registrazioni, per `/recordings/{name}`.
    pub name: String,
    pub bytes: u64,
    /// SHA-256 esadecimale minuscolo del file.
    pub sha256: String,
}

/// Metadati di un frame binario del link, oltre ai campioni.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameMeta {
    pub sequence: u64,
    pub triggered: bool,
    pub trigger_sample: Option<u64>,
    pub config: EngineConfig,
}

/// Voce di `GET /recordings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteRecording {
    pub name: String,
    pub bytes: u64,
    /// Ultima modifica, secondi Unix.
    pub modified: u64,
}
