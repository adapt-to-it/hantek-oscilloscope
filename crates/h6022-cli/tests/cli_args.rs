//! Parametri predefiniti di `measure` e uscita silenziosa con stdout chiuso.

use std::io::Read;
use std::process::{Command, Stdio};

fn h6022() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_h6022"));
    // Porta senza server: i comandi usano il simulatore locale, non l'app.
    cmd.env("H6022_PORT", "1");
    cmd
}

const MINIMAL: [&str; 11] = [
    "measure",
    "--sim",
    "--rate",
    "1M",
    "--channels",
    "1",
    "--range1",
    "5",
    "--frames",
    "1",
    "--mode",
];

#[test]
fn measure_senza_range2_ne_trigger_source() {
    let out = h6022().args(MINIMAL).arg("auto").output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("frequenza"));
}

#[test]
fn trigger_su_ch2_richiede_due_canali() {
    let out = h6022()
        .args(MINIMAL)
        .args(["auto", "--trigger-source", "2"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--channels 2"));
}

#[test]
fn stdout_chiuso_esce_senza_messaggi() {
    let mut child = h6022()
        .args(MINIMAL)
        .arg("auto")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    let status = child.wait().unwrap();
    assert!(status.success(), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}
