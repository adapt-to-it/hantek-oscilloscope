//! Applicazione desktop Tauri: motore, server MCP e comandi per il frontend in `ui/`.
//!
//! `--sim` usa il simulatore; `--no-server` non avvia il server MCP; `H6022_PORT` cambia la porta;
//! `H6022_MODE` apre l'app sulla vista indicata. Senza `--sim` e senza dispositivo l'app parte
//! senza sorgente: si sceglie poi dall'interfaccia (dispositivo, simulatore o server remoto).
//!
//! Su Android niente server MCP locale. L'Hantek sulla porta USB (OTG) si apre da UsbManager con il
//! plugin Kotlin `UsbPlugin` (vedi `usb_android`); i file salvati vanno nella cartella Download.

mod commands;
mod remote;
mod state;
#[cfg(target_os = "android")]
mod usb_android;

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex};

use h6022_core::hardware::HardwareSource;
use h6022_core::sim::SimulatedSource;
use h6022_core::{Engine, EngineHandle, SampleSource};
use h6022_view::settings::ViewSettings;
use tauri::Manager;

use crate::state::{AppState, detach, start_server};

/// Avvia l'app: punto d'ingresso del binario desktop e, su Android e iOS, della libreria caricata dall'app.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let simulated = std::env::args().any(|a| a == "--sim");
    let with_server = cfg!(desktop) && !std::env::args().any(|a| a == "--no-server");
    let port = std::env::var("H6022_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(h6022_server::DEFAULT_PORT);
    let view = ViewSettings::default();
    let config = view.initial_config();

    // Motore e sorgente iniziali. Senza sorgente il motore esiste ma non pubblica frame.
    let (engine, source, firmware): (EngineHandle, &str, Option<u16>) = if simulated {
        let engine = Engine::start(Box::new(SimulatedSource::bench_default()), config)
            .expect("avvio del motore");
        (engine, "simulator", None)
    } else {
        match HardwareSource::open() {
            Ok(source) => {
                let firmware = source.firmware_version();
                let source: Box<dyn SampleSource> = Box::new(source);
                let engine = Engine::start(source, config).expect("avvio del motore");
                (engine, "hardware", Some(firmware))
            }
            Err(e) => {
                eprintln!("device not available ({e}): no source");
                (state::spawn_idle(config), "none", None)
            }
        }
    };

    let state = AppState {
        analysis: Mutex::new(Default::default()),
        engine: Arc::new(Mutex::new(engine)),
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
        display_visible: Arc::new(AtomicBool::new(true)),
        display_generation: Arc::new(AtomicU64::new(0)),
        previous_mode: Mutex::new(None),
        server: Mutex::new(None),
        server_status: Mutex::new(String::new()),
        recorder: h6022_server::RecorderSlot::default(),
    };
    start_server(&state);

    let builder = tauri::Builder::default();
    #[cfg(target_os = "android")]
    let builder = builder.plugin(usb_android::init());
    let app = builder
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::status,
            commands::get_view,
            commands::set_view,
            commands::run_command,
            commands::set_columns,
            commands::set_display_visible,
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
            #[cfg(mobile)]
            if let Some(dir) = mobile_recordings_root(app.handle()) {
                h6022_record::set_recordings_root(dir);
            }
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
            // Dopo questo evento tao chiama `exit`, che distrugge i mutex nativi mentre i thread grafici
            // di Android (hwuiTask) li usano ancora: il processo finisce in abort. `_exit` termina senza
            // distruttori; file e collegamento sono già chiusi da `detach`.
            #[cfg(target_os = "android")]
            unsafe {
                libc::_exit(0)
            };
        }
    });
}

/// Radice dei file salvati su telefono: la cartella Download pubblica, dove l'utente li ritrova con
/// il file manager, se l'app ci può scrivere (Android 11 e successivi); altrimenti la cartella dati
/// dell'app.
#[cfg(mobile)]
fn mobile_recordings_root(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    let path = app.path();
    // Su Android download_dir() è la cartella privata Android/data/<app>/files/Download, che i file
    // manager non mostrano: prima si prova quella pubblica, dove da Android 11 l'app crea i propri file.
    #[cfg(target_os = "android")]
    let public = Some(std::path::PathBuf::from("/storage/emulated/0/Download"));
    #[cfg(not(target_os = "android"))]
    let public: Option<std::path::PathBuf> = None;
    [public, path.download_dir().ok(), path.app_data_dir().ok()]
        .into_iter()
        .flatten()
        .find(|dir| writable(&dir.join("h6022-recordings")))
}

/// Vero se nella cartella, creata se manca, si può creare un file.
#[cfg(mobile)]
fn writable(dir: &std::path::Path) -> bool {
    let probe = dir.join(".h6022-probe");
    let ok = std::fs::create_dir_all(dir).is_ok() && std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}
