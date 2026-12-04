//! Comandi instradati: con `h6022 serve` in ascolto, `h6022` passa dal server invece
//! di aprire l'USB da solo.

use std::net::TcpStream;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

/// Avvia `h6022 serve --sim` sulla porta data e attende che sia in ascolto.
/// Il server termina quando si chiude il suo stdin (il guard lo tiene aperto).
struct Server {
    child: Child,
    port: u16,
}

impl Server {
    fn start() -> Self {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let child = Command::new(env!("CARGO_BIN_EXE_h6022"))
            .args([
                "serve",
                "--sim",
                "--port",
                &port.to_string(),
                "--stop-on-stdin-eof",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut server = Server { child, port };
        let deadline = Instant::now() + Duration::from_secs(10);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            if Instant::now() > deadline {
                server.stop();
                panic!("il server di test non è partito");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        server
    }

    /// Esegue il binario con `H6022_PORT` puntato al server di test.
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_h6022"))
            .args(args)
            .env("H6022_PORT", self.port.to_string())
            .output()
            .unwrap()
    }

    /// Chiude stdin e attende l'uscita del server.
    fn stop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Configurazione attuale del server, come JSON testuale.
fn get_config(server: &Server) -> String {
    let out = server.run(&[
        "tool",
        "--port",
        &server.port.to_string(),
        "--no-spawn",
        "get-config",
    ]);
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn temp_csv(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("h6022-routed-{tag}-{}.csv", std::process::id()))
}

#[test]
fn measure_passa_dal_server_e_ripristina_la_configurazione() {
    let server = Server::start();
    let before = get_config(&server);

    let out = server.run(&[
        "measure",
        "--rate",
        "1M",
        "--channels",
        "2",
        "--range1",
        "5",
        "--range2",
        "5",
        "--frames",
        "2",
        "--trigger-source",
        "1",
        "--mode",
        "auto",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("frequenza"), "{stdout}");

    assert_eq!(get_config(&server), before);
}

#[test]
fn capture_scrive_csv_con_colonna_del_tempo() {
    let server = Server::start();
    let out_path = temp_csv("capture");
    let _ = std::fs::remove_file(&out_path);

    let out = server.run(&[
        "capture",
        "--rate",
        "1M",
        "--channels",
        "2",
        "--range1",
        "5",
        "--range2",
        "5",
        "--samples",
        "1000",
        "--out",
        out_path.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let text = std::fs::read_to_string(&out_path).unwrap();
    let _ = std::fs::remove_file(&out_path);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1001, "righe: {}", lines.len());
    assert_eq!(lines[0], "t_s,ch1_v,ch2_v");
}

#[test]
fn capture_raw_non_e_disponibile_con_il_server() {
    let server = Server::start();
    let out_path = temp_csv("raw");

    let out = server.run(&[
        "capture",
        "--rate",
        "1M",
        "--channels",
        "1",
        "--range1",
        "5",
        "--range2",
        "5",
        "--samples",
        "100",
        "--out",
        out_path.to_str().unwrap(),
        "--raw",
    ]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("--raw"), "{stderr}");
    assert!(!out_path.exists());
}

#[test]
fn eeprom_con_il_server_fallisce_e_suggerisce_tool() {
    let server = Server::start();

    let out = server.run(&["eeprom", "--offset", "0", "--len", "4"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("h6022 tool"), "{stderr}");
}

/// Con l'app a un canale e i comandi a uno o due canali funzionano
/// e la portata di CH2 cambiata dal comando torna quella dell'app.
#[test]
fn ripristino_con_app_a_un_canale() {
    let server = Server::start();
    let port = server.port.to_string();
    let tool = |args: &[&str]| {
        let mut all = vec!["tool", "--port", port.as_str(), "--no-spawn"];
        all.extend_from_slice(args);
        let out = server.run(&all);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    tool(&["set-config", "--range2-v", "5"]);
    tool(&["set-config", "--channels", "1"]);
    let before = get_config(&server);

    let measure = [
        "measure", "--rate", "1M", "--range1", "5", "--range2", "1", "--frames", "1",
    ];
    for channels in ["1", "2"] {
        let mut args = measure.to_vec();
        args.extend_from_slice(&[
            "--channels",
            channels,
            "--trigger-source",
            "1",
            "--mode",
            "auto",
        ]);
        let out = server.run(&args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            get_config(&server),
            before,
            "dopo measure a {channels} canali"
        );
    }

    // Trigger dell'app su CH2: capture a un canale lo sposta su CH1 e poi lo ripristina.
    tool(&["set-config", "--channels", "2", "--trigger-source", "2"]);
    let before = get_config(&server);
    let csv = temp_csv("trigger-ch2");
    let out = server.run(&[
        "capture",
        "--rate",
        "1M",
        "--channels",
        "1",
        "--range1",
        "5",
        "--range2",
        "5",
        "--samples",
        "1000",
        "--out",
        csv.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_file(&csv);
    assert_eq!(get_config(&server), before);
}
