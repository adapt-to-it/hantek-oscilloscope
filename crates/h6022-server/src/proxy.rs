//! Proxy MCP su stdio verso il server HTTP locale.
//!
//! Claude Code avvia il proxy a ogni sessione, quindi il server MCP non risulta mai guasto
//! se l'app non è ancora aperta. L'elenco degli strumenti è statico. Alla prima chiamata il
//! proxy si collega al server già attivo oppure ne avvia uno. Il dispositivo USB resta di
//! un solo processo: il proxy non lo apre mai.

use std::net::{SocketAddr, TcpStream};
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig,
};
use rmcp::service::{RequestContext, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::{ErrorData, RoleClient, RoleServer, ServerHandler, ServiceExt};
use tokio::sync::Mutex;

use crate::tools::H6022Mcp;

/// Attesa massima per l'apertura della porta dopo l'avvio del server.
const START_TIMEOUT: Duration = Duration::from_secs(20);

/// Come avviare il server quando non risponde nessuno.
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
}

/// Processo figlio terminato insieme al proxy: libera il dispositivo USB.
struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[derive(Default)]
struct Upstream {
    client: Option<RunningService<RoleClient, ()>>,
    child: Option<ChildGuard>,
}

#[derive(Clone)]
pub struct Proxy {
    config: Arc<ProxyConfig>,
    upstream: Arc<Mutex<Upstream>>,
}

impl Proxy {
    pub fn new(config: ProxyConfig) -> Proxy {
        Proxy { config: Arc::new(config), upstream: Arc::default() }
    }

    fn port_open(&self) -> bool {
        TcpStream::connect_timeout(&self.config.addr, Duration::from_millis(300)).is_ok()
    }

    /// Garantisce un server in ascolto e un client collegato.
    async fn ensure(&self, up: &mut Upstream) -> Result<(), String> {
        if up.client.as_ref().is_some_and(|c| !c.is_closed()) {
            return Ok(());
        }
        up.client = None;
        let addr = self.config.addr;
        if !self.port_open() {
            let spawn = self.config.spawn.as_ref().ok_or_else(|| {
                format!("Nessun server su {addr}: avviare l'app o `h6022 serve`.")
            })?;
            up.child = None;
            let child = Command::new(&spawn.program)
                .args(&spawn.args)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("Avvio del server ({}) non riuscito: {e}", spawn.program))?;
            up.child = Some(ChildGuard(child));
            let start = Instant::now();
            while !self.port_open() {
                if let Some(ChildGuard(child)) = up.child.as_mut()
                    && let Ok(Some(status)) = child.try_wait()
                {
                    up.child = None;
                    return Err(format!(
                        "Il server è terminato subito ({status}). Dispositivo collegato e libero? \
                         Avviare l'app o `h6022 serve` a mano per vedere l'errore."
                    ));
                }
                if start.elapsed() > START_TIMEOUT {
                    return Err(format!("Il server non risponde su {addr} dopo {START_TIMEOUT:?}."));
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        let transport = StreamableHttpClientTransport::from_uri(format!("http://{addr}/mcp"));
        let client = ().serve(transport).await.map_err(|e| format!("Collegamento a {addr}: {e}"))?;
        up.client = Some(client);
        Ok(())
    }

    async fn forward(&self, request: CallToolRequestParams) -> Result<CallToolResponse, String> {
        let mut up = self.upstream.lock().await;
        let mut last = String::new();
        // Secondo tentativo: il server può essere stato riavviato dopo l'ultima chiamata.
        for _ in 0..2 {
            self.ensure(&mut up).await?;
            let client = up.client.as_ref().expect("client collegato");
            match client.call_tool_once(request.clone()).await {
                Ok(result) => return Ok(result),
                Err(e @ rmcp::ServiceError::McpError(_)) => return Err(e.to_string()),
                Err(e) => {
                    last = e.to_string();
                    up.client = None;
                }
            }
        }
        Err(last)
    }
}

impl ServerHandler for Proxy {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions(
            "Oscilloscopio Hantek 6022BE. Il server viene avviato al primo uso se l'app non è aperta.",
        )
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult { tools: H6022Mcp::tool_definitions(), ..Default::default() })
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
    // Chiude il client e il figlio avviato dal proxy.
    let mut up = proxy.upstream.lock().await;
    up.client = None;
    up.child = None;
    Ok(())
}
