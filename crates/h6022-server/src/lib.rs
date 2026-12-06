//! Server dell'oscilloscopio: su `127.0.0.1`, o in LAN con le regole di `access`.
//!
//! - `/mcp`: Model Context Protocol, trasporto HTTP streamable.
//! - `/ws`: WebSocket binario con i frame del motore (formato in `ws`).
//! - `/health`: `{"ok":true,"version":"..."}`.
//! - `/link`: WebSocket con cui l'app guida da remoto il motore (`link_proto`).
//! - `/recordings`: file della cartella delle registrazioni (`recordings`).
//!
//! Il server gira in un runtime tokio su un thread proprio: GUI e CLI restano sincrone.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use h6022_core::EngineHandle;
use h6022_record::Recorder;

pub mod access;
pub mod api;
pub mod api_decode;
pub mod decode_tools;
pub mod http;
pub mod link;
pub mod link_proto;
pub mod proxy;
pub mod recordings;
pub mod tools;
pub mod ws;

pub use access::RemoteAccess;
pub use http::{ServerHandle, spawn, spawn_with};

/// Registrazione in corso o finita per limite, condivisa da chi avvia e ferma i file.
pub type RecorderSlot = Arc<Mutex<Option<Recorder>>>;

/// Porta predefinita: 6022, come il modello.
pub const DEFAULT_PORT: u16 = 6022;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    pub addr: SocketAddr,
    /// Modalità LAN: `addr` può essere un indirizzo di rete e valgono le regole di `access`.
    /// `None` accetta solo client sulla stessa macchina.
    pub remote: Option<RemoteAccess>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            addr: SocketAddr::from(([127, 0, 0, 1], DEFAULT_PORT)),
            remote: None,
        }
    }
}

/// Stato condiviso da MCP e WebSocket.
#[derive(Clone)]
pub struct AppState {
    pub engine: EngineHandle,
    /// "hardware" o "simulator".
    pub source: &'static str,
    /// Indirizzo effettivo dopo il bind, per comporre `websocket_url`.
    pub addr: SocketAddr,
    pub recorder: RecorderSlot,
    /// Regole della modalità LAN, `None` per il server solo locale.
    pub remote: Option<Arc<RemoteAccess>>,
}
