//! Test di integrazione del server: `/health` con HTTP scritto a mano, poi il client MCP.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use h6022_core::sim::SimulatedSource;
use h6022_core::{Engine, EngineConfig, Slope, TriggerConfig, TriggerKind, TriggerMode};
use h6022_server::{ServerConfig, spawn};
use h6022_usb::{AcquisitionConfig, Channel, ChannelMode, Coupling, SampleRate, VoltageRange};
use rmcp::ServiceExt;
use rmcp::transport::StreamableHttpClientTransport;

fn config() -> EngineConfig {
    EngineConfig {
        acquisition: AcquisitionConfig {
            sample_rate: SampleRate::nearest(1e6),
            mode: ChannelMode::Dual,
            range: [VoltageRange::V5; 2],
            coupling: [Coupling::Dc; 2],
        },
        trigger: TriggerConfig {
            source: Channel::Ch1,
            kind: TriggerKind::Edge {
                slope: Slope::Rising,
            },
            level: 1.5,
            hysteresis: 0.1,
            holdoff: 0.0,
        },
        mode: TriggerMode::Auto,
        record_length: 1000,
        pretrigger: 0.25,
        probe: [1.0, 1.0],
    }
}

fn get_health(addr: SocketAddr) -> String {
    let mut stream = TcpStream::connect(addr).expect("connessione a /health");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        stream,
        "GET /health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

/// Status della risposta a una GET con l'intestazione Host data.
fn status_with_host(addr: SocketAddr, path: &str, host: &str) -> u16 {
    let mut stream = TcpStream::connect(addr).expect("connessione");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response[9..12].parse().expect("riga di stato")
}

#[test]
fn host_non_di_loopback_rifiutato_su_tutte_le_rotte() {
    let engine = Engine::start(Box::new(SimulatedSource::bench_default()), config()).unwrap();
    let addr = SocketAddr::from(([127, 0, 0, 1], 0));
    let server = spawn(
        engine.clone(),
        "simulator",
        ServerConfig { addr, remote: None },
    )
    .unwrap();
    let bound = server.addr();
    // DNS rebinding: la pagina di un sito risolve il proprio nome in 127.0.0.1.
    for path in ["/health", "/ws", "/mcp"] {
        assert_eq!(
            status_with_host(bound, path, "attacker.example"),
            403,
            "{path}"
        );
    }
    assert_eq!(
        status_with_host(bound, "/health", &format!("localhost:{}", bound.port())),
        200
    );
    server.shutdown();
    engine.shutdown().unwrap();
}

/// Un server precedente alla 0.2.16 non manda `device`: l'app lo legge come collegato, quindi
/// app e server di versioni diverse continuano a parlarsi con il protocollo 1.
#[test]
fn link_status_senza_device_vale_connected() {
    let status = h6022_server::link_proto::LinkStatus {
        config: config(),
        state: h6022_core::RunState::Running,
        stats: h6022_core::EngineStats::default(),
        recording: None,
        quota: None,
        idle: false,
        device: h6022_core::DeviceState::Missing,
    };
    let mut json = serde_json::to_value(&status).unwrap();
    assert_eq!(json["device"], "missing");
    json.as_object_mut().unwrap().remove("device");
    let old: h6022_server::link_proto::LinkStatus = serde_json::from_value(json).unwrap();
    assert_eq!(old.device, h6022_core::DeviceState::Connected);
    assert_eq!(h6022_server::link_proto::LINK_PROTOCOL, 1);
}

/// Hantek che non c'è: il motore parte lo stesso, il server risponde e lo dice.
struct Absent;

impl h6022_core::SampleSource for Absent {
    fn configure(&mut self, _: &AcquisitionConfig) -> h6022_core::CoreResult<()> {
        Ok(())
    }

    fn read(&mut self, _: &mut h6022_core::Block) -> h6022_core::CoreResult<()> {
        std::thread::sleep(Duration::from_millis(20));
        Err(h6022_usb::Error::NotFound.into())
    }

    fn calibration(&self) -> h6022_usb::Calibration {
        h6022_usb::Calibration::default()
    }

    fn stop(&mut self) -> h6022_core::CoreResult<()> {
        Ok(())
    }

    fn connected(&self) -> bool {
        false
    }

    fn can_reconnect(&self) -> bool {
        true
    }

    fn reconnect(&mut self) -> h6022_core::CoreResult<bool> {
        Ok(false)
    }
}

#[test]
fn server_without_device_reports_it_on_health_and_in_device_status() {
    let engine = Engine::start(Box::new(Absent), config()).unwrap();
    let addr = SocketAddr::from(([127, 0, 0, 1], 0));
    let server = spawn(
        engine.clone(),
        "hardware",
        ServerConfig { addr, remote: None },
    )
    .unwrap();
    let bound = server.addr();

    let health = get_health(bound);
    assert!(health.starts_with("HTTP/1.1 200"), "risposta: {health}");
    assert!(
        health.contains(r#""device":"missing""#),
        "risposta: {health}"
    );

    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let transport = StreamableHttpClientTransport::from_uri(format!("http://{bound}/mcp"));
        let client = ().serve(transport).await.expect("handshake MCP");
        let status = client
            .call_tool(rmcp::model::CallToolRequestParams::new("device_status"))
            .await
            .expect("device_status");
        let json = serde_json::to_string(&status).unwrap();
        assert!(json.contains(r#"device\":\"missing"#), "risposta: {json}");
        assert!(
            json.contains("no Hantek 6022 is connected"),
            "risposta: {json}"
        );

        let snapshot = client
            .call_tool(rmcp::model::CallToolRequestParams::new("snapshot"))
            .await;
        let failed = snapshot.is_err() || snapshot.as_ref().is_ok_and(|r| r.is_error == Some(true));
        assert!(
            failed,
            "snapshot senza dispositivo deve fallire: {snapshot:?}"
        );
        let _ = client.cancel().await;
    });
    server.shutdown();
    engine.shutdown().unwrap();
}

#[test]
fn ws_tells_the_client_when_the_device_is_missing() {
    let engine = Engine::start(Box::new(Absent), config()).unwrap();
    let addr = SocketAddr::from(([127, 0, 0, 1], 0));
    let server = spawn(
        engine.clone(),
        "hardware",
        ServerConfig { addr, remote: None },
    )
    .unwrap();
    let bound = server.addr();

    let mut stream = TcpStream::connect(bound).expect("connessione a /ws");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        stream,
        "GET /ws HTTP/1.1\r\nHost: {bound}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    )
    .unwrap();
    let mut received = Vec::new();
    let mut buf = [0u8; 512];
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => received.extend_from_slice(&buf[..n]),
        }
        if String::from_utf8_lossy(&received).contains(r#"{"device":"missing"}"#) {
            break;
        }
    }
    let text = String::from_utf8_lossy(&received);
    assert!(text.starts_with("HTTP/1.1 101"), "risposta: {text}");
    assert!(text.contains(r#"{"device":"missing"}"#), "risposta: {text}");
    server.shutdown();
    engine.shutdown().unwrap();
}

/// Con l'Hantek collegato `/ws` manda solo frame binari, come prima: i client che trattano un
/// messaggio di testo come errore continuano a funzionare.
#[test]
fn ws_con_dispositivo_manda_solo_binario() {
    let engine = Engine::start(Box::new(SimulatedSource::bench_default()), config()).unwrap();
    let addr = SocketAddr::from(([127, 0, 0, 1], 0));
    let server = spawn(
        engine.clone(),
        "simulator",
        ServerConfig { addr, remote: None },
    )
    .unwrap();
    let bound = server.addr();

    let mut stream = TcpStream::connect(bound).expect("connessione a /ws");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        stream,
        "GET /ws HTTP/1.1\r\nHost: {bound}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    )
    .unwrap();
    let mut received = Vec::new();
    let mut buf = [0u8; 4096];
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    // Il primo byte dopo gli header è l'opcode del primo messaggio: 0x82 binario, 0x81 testo.
    let first = loop {
        assert!(
            std::time::Instant::now() < deadline,
            "nessun messaggio da /ws"
        );
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => panic!(
                "connessione chiusa: {:?}",
                String::from_utf8_lossy(&received)
            ),
            Ok(n) => received.extend_from_slice(&buf[..n]),
        }
        if let Some(end) = received.windows(4).position(|w| w == b"\r\n\r\n")
            && received.len() > end + 4
        {
            break received[end + 4];
        }
    };
    assert!(received.starts_with(b"HTTP/1.1 101"));
    assert_eq!(
        first, 0x82,
        "il primo messaggio deve essere un frame binario"
    );
    server.shutdown();
    engine.shutdown().unwrap();
}

#[test]
fn health_mcp_e_shutdown() {
    let engine = Engine::start(Box::new(SimulatedSource::bench_default()), config()).unwrap();
    let addr = SocketAddr::from(([127, 0, 0, 1], 0));
    let server = spawn(
        engine.clone(),
        "simulator",
        ServerConfig { addr, remote: None },
    )
    .unwrap();
    let bound = server.addr();
    assert_ne!(bound.port(), 0);

    let health = get_health(bound);
    assert!(health.starts_with("HTTP/1.1 200"), "risposta: {health}");
    assert!(health.contains("ok"), "risposta: {health}");

    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let transport = StreamableHttpClientTransport::from_uri(format!("http://{bound}/mcp"));
        let client = ().serve(transport).await.expect("handshake MCP");

        let tools = client.list_all_tools().await.expect("list_tools");
        let tools_json = serde_json::to_string(&tools).unwrap();
        assert!(
            tools_json.contains("\"device_status\""),
            "tool: {tools_json}"
        );
        assert!(tools_json.contains("\"capture\""), "tool: {tools_json}");

        let status = client
            .call_tool(rmcp::model::CallToolRequestParams::new("device_status"))
            .await
            .expect("call_tool device_status");
        let status_json = serde_json::to_string(&status).unwrap();
        assert!(status_json.contains("simulator"), "risposta: {status_json}");

        client.cancel().await.ok();
    });

    server.shutdown();
    let _ = engine.shutdown();
}

mod proxy {
    use super::*;
    use h6022_server::proxy::{Proxy, ProxyConfig};
    use rmcp::model::CallToolRequestParams;

    async fn connect(addr: SocketAddr) -> rmcp::service::RunningService<rmcp::RoleClient, ()> {
        let (a, b) = tokio::io::duplex(1 << 16);
        let proxy = Proxy::new(ProxyConfig {
            addr,
            spawn: None,
            token: None,
        });
        tokio::spawn(async move {
            if let Ok(running) = proxy.serve(a).await {
                let _ = running.waiting().await;
            }
        });
        ().serve(b).await.expect("handshake con il proxy")
    }

    fn free_addr() -> SocketAddr {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    }

    #[test]
    fn senza_server_elenca_gli_strumenti_e_segnala_l_errore_poi_si_collega() {
        let addr = free_addr();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let client = connect(addr).await;
            let tools = client
                .list_all_tools()
                .await
                .expect("list_tools senza server");
            assert!(tools.iter().any(|t| t.name == "device_status"));

            let down = client
                .call_tool(CallToolRequestParams::new("device_status"))
                .await
                .unwrap();
            assert_eq!(down.is_error, Some(true));
            let text = serde_json::to_string(&down).unwrap();
            assert!(text.contains("start the app"), "risposta: {text}");

            let engine =
                Engine::start(Box::new(SimulatedSource::bench_default()), config()).unwrap();
            let server = spawn(
                engine.clone(),
                "simulator",
                ServerConfig { addr, remote: None },
            )
            .unwrap();
            let up = client
                .call_tool(CallToolRequestParams::new("device_status"))
                .await
                .unwrap();
            assert_ne!(up.is_error, Some(true));
            assert!(serde_json::to_string(&up).unwrap().contains("simulator"));

            // Server fermato e riavviato: il proxy si ricollega.
            server.shutdown();
            let server = spawn(
                engine.clone(),
                "simulator",
                ServerConfig { addr, remote: None },
            )
            .unwrap();
            let again = client
                .call_tool(CallToolRequestParams::new("device_status"))
                .await
                .unwrap();
            assert_ne!(again.is_error, Some(true), "{again:?}");

            client.cancel().await.ok();
            server.shutdown();
            let _ = engine.shutdown();
        });
    }
}
