//! `h6022 help`: guida completa e help di un comando annidato.

use std::process::Command;

fn h6022(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_h6022"))
        .args(args)
        .output()
        .expect("avvio di h6022")
}

#[test]
fn guida_completa_elenca_comandi_e_strumenti() {
    let out = h6022(&["help"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    for expected in [
        "h6022 measure",
        "--probe1",
        "h6022 tool set-config",
        "--trigger-logic",
        "h6022 tool decode",
    ] {
        assert!(text.contains(expected), "manca {expected}");
    }
    // Le opzioni di collegamento compaiono una volta sola, non per ogni strumento.
    let tool = &text[text.find("## h6022 tool").expect("sezione tool")..];
    assert_eq!(tool.matches("--no-spawn").count(), 1);
}

#[test]
fn help_di_un_comando_annidato() {
    let out = h6022(&["help", "tool", "measure"]);
    assert!(out.status.success());
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains("h6022 tool measure")
    );
    assert!(!h6022(&["help", "inesistente"]).status.success());
}
