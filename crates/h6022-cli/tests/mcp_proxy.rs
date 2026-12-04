//! Il proxy avvia `h6022 serve --sim` quando nessun server è attivo.

use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::{ConfigureCommandExt, TokioChildProcess};

#[test]
fn avvia_il_server_al_primo_uso() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let transport = TokioChildProcess::new(
            tokio::process::Command::new(env!("CARGO_BIN_EXE_h6022")).configure(|c| {
                c.args(["mcp-proxy", "--sim", "--port", &port.to_string()]);
            }),
        )
        .unwrap();
        let client = ().serve(transport).await.expect("handshake");
        assert!(!client.list_all_tools().await.unwrap().is_empty());
        let status = client
            .call_tool(CallToolRequestParams::new("device_status"))
            .await
            .unwrap();
        assert_ne!(status.is_error, Some(true), "{status:?}");
        assert!(
            serde_json::to_string(&status)
                .unwrap()
                .contains("simulator")
        );
        client.cancel().await.ok();
    });
    // Il figlio avviato dal proxy deve essere terminato: la porta si libera.
    for _ in 0..50 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("il server avviato dal proxy è ancora attivo");
}
