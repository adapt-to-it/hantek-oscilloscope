//! Comandi per gli agenti: `h6022 tool <strumento>`, un sottocomando per ogni strumento MCP,
//! generato dallo schema dei suoi argomenti. Usa l'app o `h6022 serve` se sono in ascolto,
//! altrimenti avvia `h6022 serve` per la durata del comando.

use std::time::Duration;

use crate::target::Target;
use anyhow::{Context, Result, bail};
use clap::builder::PossibleValuesParser;
use clap::{Arg, ArgAction, ArgMatches, Command};
use h6022_server::DEFAULT_PORT;
use h6022_server::proxy::{Proxy, ProxyConfig, SpawnCommand};
use rmcp::model::Tool;
use serde_json::{Map, Value};

/// Nome del sottocomando.
pub const NAME: &str = "tool";

/// Intervallo di controllo dello stato della registrazione quando il server è avviato dal comando.
const POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Sottocomando `tool`: opzioni di collegamento `--port`, `--sim`, `--no-spawn` e un
/// sottocomando per strumento, nome in kebab-case, con un'opzione per proprietà.
pub fn command(tools: &[Tool]) -> Command {
    let mut command = Command::new(NAME)
        .about("Chiama gli strumenti MCP da riga di comando")
        .subcommand_required(true)
        .arg_required_else_help(true)
        .arg(
            Arg::new("port")
                .long("port")
                .global(true)
                .value_parser(clap::value_parser!(u16))
                .default_value(DEFAULT_PORT.to_string())
                .help("Porta del server")
                .help_heading("Connessione"),
        )
        .arg(
            Arg::new("host")
                .long("host")
                .global(true)
                .help("Server su un altro computer (`h6022 serve --lan`) o H6022_HOST: niente avvio automatico")
                .help_heading("Connessione"),
        )
        .arg(
            Arg::new("token")
                .long("token")
                .global(true)
                .help("Segreto del server remoto, o H6022_TOKEN (meglio: l'argomento è visibile agli altri utenti)")
                .help_heading("Connessione"),
        )
        .arg(
            Arg::new("sim")
                .long("sim")
                .global(true)
                .action(ArgAction::SetTrue)
                .help("Se il server non è attivo, avvialo con il simulatore")
                .help_heading("Connessione"),
        )
        .arg(
            Arg::new("no_spawn")
                .long("no-spawn")
                .global(true)
                .action(ArgAction::SetTrue)
                .help("Non avviare il server: ci si collega soltanto")
                .help_heading("Connessione"),
        );
    for tool in tools {
        command = command.subcommand(tool_command(tool));
    }
    command
}

/// Sottocomando di un singolo strumento: un'opzione per proprietà dello schema.
fn tool_command(tool: &Tool) -> Command {
    let required = tool.input_schema.get("required").and_then(Value::as_array);
    // Accetta anche il nome MCP originale (`device_status`), come lo scrive un agente.
    let mut command = Command::new(kebab(&tool.name));
    if tool.name.contains('_') {
        command = command.alias(tool.name.to_string());
    }
    if let Some(about) = tool.description.as_deref() {
        command = command.about(about.to_owned());
    }
    let root = Value::Object(tool.input_schema.as_ref().clone());
    for (key, schema) in properties(tool) {
        let is_required =
            required.is_some_and(|names| names.iter().any(|n| n.as_str() == Some(key.as_str())));
        // allow_hyphen_values: valori negativi come `--start-s -0.0005`.
        let mut arg = Arg::new(key.clone())
            .long(kebab(key))
            .required(is_required)
            .allow_hyphen_values(true);
        if let Some(help) = schema.get("description").and_then(Value::as_str) {
            arg = arg.help(help.to_owned());
        }
        let values = enum_values(&root, schema);
        if !values.is_empty() {
            arg = arg.value_parser(PossibleValuesParser::new(values));
        }
        command = command.arg(arg);
    }
    command
}

/// Valori ammessi di una proprietà enum, anche dietro `$ref`, `anyOf` o `oneOf`.
fn enum_values(root: &Value, schema: &Value) -> Vec<String> {
    if let Some(values) = schema.get("enum").and_then(Value::as_array) {
        return values
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
    }
    if let Some(name) = schema
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|r| r.rsplit('/').next())
    {
        let def = ["$defs", "definitions"]
            .iter()
            .find_map(|k| root.get(*k)?.get(name));
        return def.map(|d| enum_values(root, d)).unwrap_or_default();
    }
    ["anyOf", "oneOf"]
        .iter()
        .filter_map(|k| schema.get(*k)?.as_array())
        .flatten()
        .flat_map(|s| enum_values(root, s))
        .collect()
}

/// Argomenti JSON dello strumento: solo le opzioni presenti, con i nomi dello schema.
pub fn arguments(tool: &Tool, matches: &ArgMatches) -> Result<Map<String, Value>> {
    let mut args = Map::new();
    for (key, schema) in properties(tool) {
        let Some(raw) = matches.get_one::<String>(key) else {
            continue;
        };
        // Un valore di tipo stringa resta tale; gli altri sono JSON, o testo se non lo sono
        // (per esempio i valori enum, che lo schema descrive con $ref).
        let value = if is_string(schema) {
            Value::String(raw.clone())
        } else {
            serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.clone()))
        };
        args.insert(key.clone(), value);
    }
    Ok(args)
}

/// Esegue lo strumento scelto in `matches` (le matches di `tool`) e stampa il JSON su stdout.
pub fn run(tools: &[Tool], matches: &ArgMatches) -> Result<()> {
    let Some((name, sub)) = matches.subcommand() else {
        bail!("manca lo strumento da chiamare");
    };
    let tool = tools
        .iter()
        .find(|t| kebab(&t.name) == name)
        .context("strumento sconosciuto")?;
    let args = arguments(tool, sub)?;

    let port = matches
        .get_one::<u16>("port")
        .copied()
        .unwrap_or(DEFAULT_PORT);
    let target = Target::resolve(
        matches.get_one::<String>("host").cloned(),
        port,
        matches.get_one::<String>("token").cloned(),
    )?;
    let spawn = if matches.get_flag("no_spawn") || target.remote {
        None
    } else {
        Some(spawn_command(port, matches.get_flag("sim"))?)
    };
    let config = ProxyConfig {
        addr: target.addr,
        spawn,
        token: target.token,
    };
    let proxy = Proxy::new(config);

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        let outcome = call(&proxy, &tool.name, args).await;
        proxy.close().await;
        outcome
    });
    println!("{}", serde_json::to_string_pretty(&result?)?);
    Ok(())
}

/// Chiama lo strumento. Se `start_recording` ha avviato il server, questo si ferma con il
/// comando: la registrazione va chiusa qui, con i suoi limiti o con un errore.
async fn call(proxy: &Proxy, name: &str, args: Map<String, Value>) -> Result<Value> {
    let no_limits = !args.contains_key("max_seconds") && !args.contains_key("max_frames");
    let started = proxy
        .call_json(name, args)
        .await
        .map_err(anyhow::Error::msg)?;
    if name != "start_recording" || !proxy.spawned().await {
        return Ok(started);
    }
    if no_limits {
        let _ = proxy.call_json("stop_recording", Map::new()).await;
        bail!(
            "senza l'app o `h6022 serve` aperti, la registrazione richiede --max-seconds o --max-frames"
        );
    }
    loop {
        let status = proxy
            .call_json("device_status", Map::new())
            .await
            .map_err(anyhow::Error::msg)?;
        let running = status
            .pointer("/recording/running")
            .and_then(Value::as_bool);
        if running != Some(true) {
            break;
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
    proxy
        .call_json("stop_recording", Map::new())
        .await
        .map_err(anyhow::Error::msg)
}

/// Come `mcp-proxy` avvia il server: stesso programma e stessi argomenti.
fn spawn_command(port: u16, sim: bool) -> Result<SpawnCommand> {
    let mut args = ["serve", "--port", &port.to_string(), "--stop-on-stdin-eof"]
        .map(String::from)
        .to_vec();
    if sim {
        args.push("--sim".to_string());
    }
    let program = std::env::current_exe().context("percorso dell'eseguibile")?;
    Ok(SpawnCommand {
        program: program.to_string_lossy().into_owned(),
        args,
    })
}

/// Proprietà dello schema di input, nell'ordine dello schema.
fn properties(tool: &Tool) -> impl Iterator<Item = (&String, &Value)> {
    tool.input_schema
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|props| props.iter())
}

/// Vero se la proprietà è di tipo stringa, o di un tipo che include la stringa.
fn is_string(schema: &Value) -> bool {
    match schema.get("type") {
        Some(Value::String(t)) => t == "string",
        Some(Value::Array(types)) => types.iter().any(|t| t.as_str() == Some("string")),
        _ => false,
    }
}

/// Nome del sottocomando: il nome dello strumento con `-` al posto di `_`.
fn kebab(name: &str) -> String {
    name.replace('_', "-")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn demo_tool() -> Tool {
        serde_json::from_value(json!({
            "name": "demo_tool",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "max_frames": {"type": "integer", "description": "Frame massimi."},
                    "path": {"type": "string", "description": "Percorso."},
                    "format": {"$ref": "#/$defs/FormatName", "description": "Formato."}
                },
                "required": ["path"]
            }
        }))
        .unwrap()
    }

    /// Argomenti costruiti dalla riga di comando, come li vede `run`.
    fn args_of(cli: &[&str]) -> Map<String, Value> {
        let tools = [demo_tool()];
        let matches = command(&tools).try_get_matches_from(cli.to_vec()).unwrap();
        let (_, sub) = matches.subcommand().unwrap();
        arguments(&tools[0], sub).unwrap()
    }

    #[test]
    fn nome_mcp_con_trattino_basso_accettato() {
        let tools = [demo_tool()];
        let matches = command(&tools)
            .try_get_matches_from(["tool", "demo_tool", "--path", "a.csv"])
            .unwrap();
        assert_eq!(matches.subcommand_name(), Some("demo-tool"));
    }

    #[test]
    fn intero_diventa_numero() {
        let args = args_of(&["tool", "demo-tool", "--path", "a.csv", "--max-frames", "3"]);
        assert_eq!(args["max_frames"], json!(3));
    }

    #[test]
    fn stringa_resta_stringa() {
        let args = args_of(&["tool", "demo-tool", "--path", "3"]);
        assert_eq!(args["path"], json!("3"));
    }

    #[test]
    fn json_non_valido_resta_stringa() {
        let args = args_of(&["tool", "demo-tool", "--path", "a.csv", "--format", "[1"]);
        assert_eq!(args["format"], json!("[1"));
    }
}
