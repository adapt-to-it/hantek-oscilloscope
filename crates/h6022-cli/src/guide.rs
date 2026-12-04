//! `h6022 help`: guida completa di tutti i comandi in una sola uscita, generata dalla
//! definizione della riga di comando. Con un nome, l'help di quel solo comando.

use anyhow::{Result, bail};
use clap::{Arg, Command};

pub const NAME: &str = "help";

/// Sottocomando `help`, al posto di quello generato da clap.
pub fn command() -> Command {
    Command::new(NAME)
        .about("Guida completa a tutti i comandi; con un nome, per esempio `help tool measure`, solo quel comando")
        .arg(Arg::new("command").num_args(0..).help("Comando, anche annidato"))
}

/// Stampa la guida completa, o l'help del comando indicato da `path`.
pub fn run(mut root: Command, path: &[String]) -> Result<()> {
    root.build();
    if !path.is_empty() {
        let mut cmd = &mut root;
        for name in path {
            let Some(sub) = cmd.find_subcommand_mut(name) else {
                bail!("comando sconosciuto: {}", path.join(" "));
            };
            cmd = sub;
        }
        cmd.print_long_help()?;
        return Ok(());
    }
    let mut out = String::new();
    out += &format!("h6022 {}: {}\n\n", env!("CARGO_PKG_VERSION"), about(&root));
    out += INTRO;
    for sub in root
        .get_subcommands()
        .filter(|s| s.get_name() != NAME && s.get_name() != crate::agent::NAME)
    {
        describe(&mut out, &format!("h6022 {}", sub.get_name()), sub, &[]);
    }
    if let Some(tool) = root.find_subcommand(crate::agent::NAME) {
        let globals: Vec<&str> = tool
            .get_arguments()
            .filter(|a| a.is_global_set())
            .map(|a| a.get_id().as_str())
            .collect();
        out += &format!(
            "\n## h6022 tool: {}\n\nOpzioni di collegamento, valide per ogni strumento:\n",
            about(tool)
        );
        for arg in tool.get_arguments().filter(|a| a.is_global_set()) {
            out += &option(arg);
        }
        for sub in tool.get_subcommands().filter(|s| s.get_name() != NAME) {
            describe(
                &mut out,
                &format!("h6022 tool {}", sub.get_name()),
                sub,
                &globals,
            );
        }
    }
    print!("{out}");
    Ok(())
}

const INTRO: &str = "\
Con l'app o `h6022 serve` aperti, `info`, `capture` e `measure` passano dall'app e ne
ripristinano la configurazione; `bench`, `eeprom` e `capture --raw` richiedono l'USB in
esclusiva. `h6022 tool` chiama gli strumenti MCP e restituisce JSON: usa l'app o `serve` se
sono aperti, altrimenti avvia il server per la durata del comando. `capture` e `measure`
esistono sia come comandi diretti sia sotto `tool`, con parametri e uscite diverse.
H6022_PORT imposta la porta del server (predefinita 6022).

## Comandi diretti
";

fn about(cmd: &Command) -> String {
    cmd.get_about().map(|a| a.to_string()).unwrap_or_default()
}

/// Un comando: nome, descrizione e opzioni, escluse `skip` e quelle di servizio.
fn describe(out: &mut String, name: &str, cmd: &Command, skip: &[&str]) {
    *out += &format!("\n{name}\n  {}\n", about(cmd));
    for arg in cmd.get_arguments() {
        let id = arg.get_id().as_str();
        if arg.is_hide_set() || skip.contains(&id) || id == "help" || id == "version" {
            continue;
        }
        *out += &option(arg);
    }
}

/// Una riga per opzione: nome, descrizione, obbligatorietà, valori ammessi e predefinito.
fn option(arg: &Arg) -> String {
    let mut line = match arg.get_long() {
        Some(long) => format!("    --{long}"),
        None => format!("    <{}>", arg.get_id()),
    };
    if let Some(help) = arg.get_help() {
        let help = help
            .to_string()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        line += &format!("  {help}");
    }
    if arg.is_required_set() {
        line += " [obbligatoria]";
    }
    let values: Vec<String> = arg
        .get_possible_values()
        .iter()
        .map(|v| v.get_name().to_owned())
        .collect();
    if !values.is_empty() && arg.get_action().takes_values() {
        line += &format!(" [valori: {}]", values.join(", "));
    }
    let defaults: Vec<String> = arg
        .get_default_values()
        .iter()
        .map(|v| v.to_string_lossy().into_owned())
        .collect();
    if !defaults.is_empty() && arg.get_action().takes_values() {
        line += &format!(" [predefinito: {}]", defaults.join(", "));
    }
    line + "\n"
}
