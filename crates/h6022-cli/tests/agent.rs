//! `h6022 tool <strumento>` con il simulatore: il comando avvia il server se nessuno è attivo.

use std::net::TcpListener;
use std::process::{Command, Output};

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn tool(port: u16, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_h6022"))
        .args(["tool", "--sim", "--port", &port.to_string()])
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn device_status_usa_il_simulatore() {
    let port = free_port();
    let out = tool(port, &["device-status"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["source"], "simulator");
}

#[test]
fn start_recording_con_max_frames_registra_e_salva() {
    let port = free_port();
    let dir = std::env::temp_dir().join(format!("h6022-agent-{port}"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("r.csv");
    let path_str = path.to_string_lossy().into_owned();

    let out = tool(
        port,
        &["start-recording", "--path", &path_str, "--max-frames", "3"],
    );
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{stderr}");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["frames"], 3);
    assert!(path.exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn start_recording_senza_limiti_e_errore() {
    let port = free_port();
    let dir = std::env::temp_dir().join(format!("h6022-agent-nolimit-{port}"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("r.csv");
    let path_str = path.to_string_lossy().into_owned();

    let out = tool(port, &["start-recording", "--path", &path_str]);
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!out.status.success());
    assert!(stderr.contains("--max-frames"), "{stderr}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tool_senza_sottocomando_elenca_gli_strumenti() {
    let out = Command::new(env!("CARGO_BIN_EXE_h6022"))
        .arg("tool")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("device-status"), "{text}");
}

/// Valori negativi separati da spazio, come `--trigger-level-v -0.2`.
#[test]
fn opzioni_accettano_valori_negativi() {
    let port = free_port().to_string();
    let out = Command::new(env!("CARGO_BIN_EXE_h6022"))
        .args([
            "tool",
            "--sim",
            "--port",
            &port,
            "set-config",
            "--trigger-level-v",
            "-0.2",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("-0.2"));
}
