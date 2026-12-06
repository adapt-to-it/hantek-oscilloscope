//! Applicazione desktop Tauri: motore, server MCP e comandi per il frontend in `ui/`.
//!
//! `--sim` usa il simulatore; `--no-server` non avvia il server MCP; `H6022_PORT` cambia la porta;
//! `H6022_MODE` apre l'app sulla vista indicata. Senza `--sim` e senza dispositivo l'app parte
//! senza sorgente: si sceglie poi dall'interfaccia (dispositivo, simulatore o server remoto).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod remote;
mod state;

use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex};

use h6022_core::hardware::HardwareSource;
use h6022_core::sim::SimulatedSource;
use h6022_core::{Engine, EngineHandle, SampleSource};
use h6022_view::settings::ViewSettings;
use tauri::Manager;

use crate::state::{AppState, detach, start_server};

fn main() {
    let simulated = std::env::args().any(|a| a == "--sim");
    let with_server = !std::env::args().any(|a| a == "--no-server");
    let port = std::env::var("H6022_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(h6022_server::DEFAULT_PORT);
    let view = ViewSettings::default();
    let config = view.initial_config();

    // Motore e sorgente iniziali. Senza sorgente il motore esiste ma non pubblica frame.
    let (engine, idle, source, firmware): (
        EngineHandle,
        Option<h6022_core::EngineDriver>,
        &str,
        Option<u16>,
    ) = if simulated {
        let engine = Engine::start(Box::new(SimulatedSource::bench_default()), config)
            .expect("avvio del motore");
        (engine, None, "simulator", None)
    } else {
        match HardwareSource::open() {
            Ok(source) => {
                let firmware = source.firmware_version();
                let source: Box<dyn SampleSource> = Box::new(source);
                let engine = Engine::start(source, config).expect("avvio del motore");
                (engine, None, "hardware", Some(firmware))
            }
            Err(e) => {
                eprintln!("dispositivo non disponibile ({e}): nessuna sorgente");
                let (engine, driver) = Engine::driven(config);
                (engine, Some(driver), "none", None)
            }
        }
    };

    let state = AppState {
        analysis: Mutex::new(Default::default()),
        engine: Arc::new(Mutex::new(engine)),
        idle: Mutex::new(idle),
        link: Mutex::new(None),
        source: Mutex::new(source.to_string()),
        firmware: Mutex::new(firmware),
        port,
        with_server,
        keep_copy: Mutex::new(false),
        download: Arc::new(Mutex::new(None)),
        pending_download: Mutex::new(None),
        view: Arc::new(Mutex::new(view)),
        tools: Arc::new(Mutex::new(Default::default())),
        columns: Arc::new(AtomicUsize::new(1000)),
        display_generation: Arc::new(AtomicU64::new(0)),
        previous_mode: Mutex::new(None),
        server: Mutex::new(None),
        server_status: Mutex::new(String::new()),
        recorder: h6022_server::RecorderSlot::default(),
    };
    start_server(&state);

    let app = tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::status,
            commands::get_view,
            commands::set_view,
            commands::run_command,
            commands::set_columns,
            commands::subscribe_display,
            commands::get_trigger_level,
            commands::set_trigger_level,
            commands::get_acquisition,
            commands::set_acquisition,
            commands::measurements,
            commands::spectrum,
            commands::xy,
            commands::initial_mode,
            commands::decode,
            commands::start_recording,
            commands::stop_recording,
            commands::export_logic,
            commands::get_tools,
            commands::set_tools,
            commands::classify,
            commands::save_png,
            commands::use_simulator,
            commands::retry_device,
            commands::connect_remote,
            commands::disconnect_remote,
            commands::remote_recordings,
            commands::download_recording,
            commands::delete_recording,
        ])
        .setup(|app| {
            // SIGINT e SIGTERM chiudono l'app con la stessa sequenza della chiusura della finestra.
            let handle = app.handle().clone();
            let _ = ctrlc::set_handler(move || handle.exit(0));
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("avvio di Tauri");

    app.run(|handle, event| {
        if let tauri::RunEvent::Exit = event {
            // Chiude il file in corso e il collegamento: senza stop l'intestazione resta incompleta.
            let state = handle.state::<AppState>();
            detach(&state);
        }
    });
}
