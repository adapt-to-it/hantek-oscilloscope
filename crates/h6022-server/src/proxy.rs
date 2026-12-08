//! Proxy MCP su stdio verso il server HTTP locale.
//!
//! Claude Code avvia il proxy a ogni sessione, quindi il server MCP non risulta mai guasto
//! se l'app non è ancora aperta. L'elenco degli strumenti è statico. Alla prima chiamata il
//! proxy si collega al server già attivo oppure ne avvia uno. Il dispositivo USB resta di
//! un solo processo: il proxy non lo apre mai.

use std::net::SocketAddr;
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig,
};
use rmcp::service::{RequestContext, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::{ErrorData, RoleClient, RoleServer, ServerHandler, ServiceExt};
use tokio::sync::Mutex;

use crate::tools::H6022Mcp;

/// Attesa massima per l'apertura della porta dopo l'avvio del server.
const START_TIMEOUT: Duration = Duration::from_secs(20);

/// Come avviare il server quando non risponde nessuno. Il comando deve fermarsi in modo
/// pulito alla chiusura del proprio stdin.
#[derive(Debug, Clone)]
pub struct SpawnCommand {
    pub program: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ProxyConfig {
    pub addr: SocketAddr,
    /// `None`: ci si collega soltanto, senza avviare nulla.
    pub spawn: Option<SpawnCommand>,
    /// Segreto per un server remoto, inviato come `Authorization: Bearer`.
    pub token: Option<String>,
}

/// Attesa massima dello spegnimento pulito del figlio prima di terminarlo a forza.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// Processo figlio terminato insieme al proxy: libera il dispositivo USB.
///
/// Il figlio riceve uno stdin in pipe e si ferma quando la pipe si chiude, con lo stesso
/// spegnimento pulito di SIGINT. La pipe si chiude anche se il proxy viene ucciso, quindi il
/// figlio non resta orfano con il dispositivo occupato. `kill` solo se non si ferma in tempo:
/// interrompe lo streaming a metà e lascia il firmware senza risposta.
struct ChildGuard {
    child: Child,
    stdin: Option<std::process::ChildStdin>,
}

impl ChildGuard {
    fn new(mut child: Child) -> ChildGuard {
        let stdin = child.stdin.take();
        ChildGuard { child, stdin }
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let start = Instant::now();
        while start.elapsed() < STOP_TIMEOUT {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
struct Upstream {
    client: Option<RunningService<RoleClient, ()>>,
    /// Cresce a ogni collegamento: una chiamata fallita scarta solo il client che ha usato.
    generation: u64,
    child: Option<ChildGuard>,
}

#[derive(Clone)]
pub struct Proxy {
    config: Arc<ProxyConfig>,
    upstream: Arc<Mutex<Upstream>>,
}

impl Proxy {
    pub fn new(config: ProxyConfig) -> Proxy {
        Proxy {
            config: Arc::new(config),
            upstream: Arc::default(),
        }
    }

    async fn port_open(&self) -> bool {
        let connect = tokio::net::TcpStream::connect(self.config.addr);
        matches!(
            tokio::time::timeout(Duration::from_millis(300), connect).await,
            Ok(Ok(_))
        )
    }

    /// Garantisce un server in ascolto e un client collegato.
    async fn ensure(&self, up: &mut Upstream) -> Result<(), String> {
        if up.client.as_ref().is_some_and(|c| !c.is_closed()) {
            return Ok(());
        }
        up.client = None;
        let addr = self.config.addr;
        if !self.port_open().await {
            let spawn =
                self.config.spawn.as_ref().ok_or_else(|| {
                    format!("No server at {addr}: start the app or `h6022 serve`.")
                })?;
            up.child = None;
            let child = Command::new(&spawn.program)
                .args(&spawn.args)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("Starting the server ({}) failed: {e}", spawn.program))?;
            up.child = Some(ChildGuard::new(child));
            let start = Instant::now();
            while !self.port_open().await {
                if let Some(guard) = up.child.as_mut()
                    && let Ok(Some(status)) = guard.child.try_wait()
                {
                    up.child = None;
                    return Err(format!(
                        "The server exited right away ({status}). Is the device connected and free? \
                         Start the app or `h6022 serve` by hand to see the error."
                    ));
                }
                if start.elapsed() > START_TIMEOUT {
                    return Err(format!(
                        "The server does not answer at {addr} after {START_TIMEOUT:?}."
                    ));
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        // Un server appena avviato può accettare la connessione prima di rispondere su /mcp.
        let start = Instant::now();
        loop {
            let mut transport_config =
                StreamableHttpClientTransportConfig::with_uri(format!("http://{addr}/mcp"));
            if let Some(token) = &self.config.token {
                transport_config = transport_config.auth_header(token.clone());
            }
            let transport = StreamableHttpClientTransport::from_config(transport_config);
            match ().serve(transport).await {
                Ok(client) => {
                    up.client = Some(client);
                    up.generation += 1;
                    return Ok(());
                }
                Err(_) if up.child.is_some() && start.elapsed() < START_TIMEOUT => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(e) => return Err(format!("Connecting to {addr}: {e}")),
            }
        }
    }

    async fn forward(&self, request: CallToolRequestParams) -> Result<CallToolResponse, String> {
        let mut last = String::new();
        // Secondo tentativo: il server può essere stato riavviato dopo l'ultima chiamata.
        for _ in 0..2 {
            // Il lucchetto copre solo il collegamento: le chiamate procedono in parallelo,
            // così un `measure` lungo non ferma un `device_status`.
            let (peer, generation) = {
                let mut up = self.upstream.lock().await;
                self.ensure(&mut up).await?;
                (
                    up.client.as_ref().expect("client collegato").peer().clone(),
                    up.generation,
                )
            };
            match peer.call_tool_once(request.clone()).await {
                Ok(result) => return Ok(result),
                Err(e @ rmcp::ServiceError::McpError(_)) => return Err(e.to_string()),
                Err(e) => {
                    last = e.to_string();
                    let mut up = self.upstream.lock().await;
                    // Un'altra chiamata può aver già ricollegato il client: si scarta solo quello usato.
                    if up.generation == generation {
                        up.client = None;
                    }
                }
            }
        }
        Err(last)
    }

    /// Chiama uno strumento e restituisce il risultato strutturato, o il testo se manca.
    /// `Err` con il messaggio dello strumento se la chiamata fallisce.
    pub async fn call_json(
        &self,
        name: &str,
        arguments: serde_json::Map<String, serde_json::Value>,
    ) -> Result<serde_json::Value, String> {
        let mut request = CallToolRequestParams::new(name.to_string());
        request.arguments = Some(arguments);
        let CallToolResponse::Complete(result) = self.forward(request).await? else {
            return Err(format!("{name}: response not supported by the client"));
        };
        let text = || {
            let parts: Vec<&str> = result
                .content
                .iter()
                .filter_map(|c| c.as_text())
                .map(|t| t.text.as_str())
                .collect();
            parts.join("\n")
        };
        if result.is_error == Some(true) {
            return Err(text());
        }
        Ok(result
            .structured_content
            .clone()
            .unwrap_or_else(|| serde_json::Value::String(text())))
    }

    /// Vero se il server collegato è stato avviato dal proxy e si ferma con lui.
    pub async fn spawned(&self) -> bool {
        self.upstream.lock().await.child.is_some()
    }

    /// Chiude il client e ferma in modo pulito il server avviato dal proxy.
    pub async fn close(&self) {
        let mut up = self.upstream.lock().await;
        up.client = None;
        // Lo spegnimento del figlio può attendere fino a STOP_TIMEOUT: fuori dai thread di tokio.
        if let Some(child) = up.child.take() {
            let _ = tokio::task::spawn_blocking(move || drop(child)).await;
        }
    }
}

impl ServerHandler for Proxy {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions(
            "Hantek 6022BE oscilloscope. The server starts on first use if the app is not open.",
        )
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult {
            tools: H6022Mcp::tool_definitions(),
            ..Default::default()
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        Ok(match self.forward(request).await {
            Ok(result) => result,
            Err(message) => CallToolResult::error(vec![ContentBlock::text(message)]).into(),
        })
    }
}

/// Serve il proxy su stdin/stdout fino alla chiusura del canale.
pub async fn serve_stdio(config: ProxyConfig) -> anyhow::Result<()> {
    let proxy = Proxy::new(config);
    let running = proxy.clone().serve(rmcp::transport::stdio()).await?;
    running.waiting().await?;
    proxy.close().await;
    Ok(())
}
