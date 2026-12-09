//! Avvio del server: runtime tokio su un thread proprio, router axum.

use std::net::{SocketAddr, TcpListener as StdTcpListener};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Json, Router};
use h6022_core::EngineHandle;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio_util::sync::CancellationToken;

use crate::tools::H6022Mcp;
use crate::{AppState, RecorderSlot, ServerConfig, access, link, recordings, ws};

pub struct ServerHandle {
    addr: SocketAddr,
    cancel: CancellationToken,
    thread: Option<JoinHandle<()>>,
    recorder: RecorderSlot,
}

/// Fa il bind su `config.addr` prima di restituire: un errore di porta occupata arriva qui.
/// `source` è "hardware" o "simulator".
pub fn spawn(
    engine: EngineHandle,
    source: &'static str,
    config: ServerConfig,
) -> anyhow::Result<ServerHandle> {
    spawn_with(engine, source, config, RecorderSlot::default())
}

/// Come `spawn`, con la registrazione in `recorder`: chi la condivide (l'app) vede quelle
/// avviate da MCP e viceversa.
pub fn spawn_with(
    engine: EngineHandle,
    source: &'static str,
    config: ServerConfig,
    recorder: RecorderSlot,
) -> anyhow::Result<ServerHandle> {
    let listener = StdTcpListener::bind(config.addr)?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;

    let state = AppState {
        engine,
        source,
        addr,
        recorder: Arc::clone(&recorder),
        remote: config.remote.map(Arc::new),
    };
    let cancel = CancellationToken::new();
    let token = cancel.clone();

    let thread = thread::Builder::new()
        .name("h6022-server".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("runtime tokio del server");
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).expect("listener tokio");
                let app = router(state, token.clone());
                // L'indirizzo del client serve ad `access::guard` per riconoscere quelli locali.
                let app = app.into_make_service_with_connect_info::<SocketAddr>();
                if let Err(e) = axum::serve(listener, app)
                    .with_graceful_shutdown(token.cancelled_owned())
                    .await
                {
                    eprintln!("server HTTP interrotto: {e}");
                }
            });
        })?;

    Ok(ServerHandle {
        addr,
        cancel,
        thread: Some(thread),
        recorder,
    })
}

fn router(state: AppState, cancel: CancellationToken) -> Router {
    let mcp_state = state.clone();
    let mcp = StreamableHttpService::new(
        move || Ok(H6022Mcp::new(mcp_state.clone())),
        Arc::new(LocalSessionManager::default()),
        // Host e Origin li controlla `access::guard` per tutte le rotte, con le regole LAN.
        StreamableHttpServerConfig::default()
            .disable_allowed_hosts()
            .with_cancellation_token(cancel.child_token()),
    );
    Router::new()
        .nest_service("/mcp", mcp)
        .route("/ws", get(ws::upgrade))
        .route("/health", get(health))
        .route("/link", get(link::upgrade))
        .route("/recordings", get(recordings::list))
        .route(
            "/recordings/{name}",
            get(recordings::download).delete(recordings::delete),
        )
        .layer(Extension(cancel))
        .layer(middleware::from_fn_with_state(state.clone(), awake))
        .layer(middleware::from_fn_with_state(state.clone(), access::guard))
        .with_state(state)
}

/// `idle`: il server è inattivo senza client (`serve --idle-after`). Leggerlo non lo riattiva.
async fn health(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
        "idle": state.engine.is_idle(),
        "device": state.engine.device_state().as_str(),
    }))
}

/// Una richiesta POST a `/mcp` (chiamata di un agente o di `h6022 tool`) tiene attivo il motore
/// mentre è in corso e ne rimanda lo stato inattivo. Il GET dello stream SSE di una sessione
/// MCP aperta non conta: un agente collegato ma fermo non tiene acceso l'USB.
async fn awake(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let call = request.method() == Method::POST && request.uri().path().starts_with("/mcp");
    let _awake = call.then(|| state.engine.hold());
    next.run(request).await
}

impl ServerHandle {
    /// Indirizzo effettivo (con porta 0 nel config, quella assegnata dal sistema).
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Ferma il server e la registrazione in corso, poi attende il thread.
    pub fn shutdown(mut self) {
        self.cancel.cancel();
        self.join();
        let recording = self
            .recorder
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(recording) = recording {
            let _ = recording.stop();
        }
    }

    /// Blocca finché il server non termina.
    pub fn wait(mut self) {
        self.join();
    }

    fn join(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
