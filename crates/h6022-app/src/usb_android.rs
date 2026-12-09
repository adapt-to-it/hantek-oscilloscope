//! USB su Android: elenco e apertura dei dispositivi tramite il plugin Kotlin `UsbPlugin`
//! (gen/android, UsbManager). Il plugin chiede il permesso e tiene aperta la connessione;
//! qui si duplica il file descriptor e lo si passa a nusb.

use std::os::fd::{BorrowedFd, OwnedFd};
use std::sync::OnceLock;

use h6022_usb::nusb_transport::{AndroidUsb, UsbId, set_android_usb};
use h6022_usb::{Error, Result};
use serde::{Deserialize, Serialize};
use tauri::Wry;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};

/// Argomenti dei comandi `list` e `open` del plugin.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeviceArgs {
    vendor_id: u16,
    product_id: u16,
}

/// Risposta di `list`: `{ "devices": [{ "vendorId": 1204, "productId": 24610 }] }`.
#[derive(Deserialize)]
struct ListResponse {
    devices: Vec<Listed>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    vendor_id: u16,
    product_id: u16,
}

/// Risposta di `open`: `{ "fd": 42 }`, file descriptor della UsbDeviceConnection tenuta dal plugin.
#[derive(Deserialize)]
struct OpenResponse {
    fd: i32,
}

struct PluginUsb(PluginHandle<Wry>);

/// Il plugin, per i comandi che non passano da `AndroidUsb`.
static PLUGIN: OnceLock<PluginHandle<Wry>> = OnceLock::new();

/// Risposta di `localNetwork`: `{ "granted": true }`.
#[derive(Deserialize)]
struct LocalNetworkResponse {
    granted: bool,
}

/// Chiede ad Android il permesso di rete locale (necessario dal livello 37). Vero se concesso o se la
/// richiesta non è riuscita: in dubbio si prova comunque a collegare.
pub fn local_network_granted() -> bool {
    let Some(plugin) = PLUGIN.get() else {
        return true;
    };
    match plugin.run_mobile_plugin::<LocalNetworkResponse>("localNetwork", ()) {
        Ok(response) => response.granted,
        Err(e) => {
            eprintln!("local network permission: {e}");
            true
        }
    }
}

fn plugin_err(e: tauri::plugin::mobile::PluginInvokeError) -> Error {
    Error::Usb(e.to_string())
}

impl AndroidUsb for PluginUsb {
    fn list(&self, vendor_id: u16, product_id: u16) -> Result<Vec<UsbId>> {
        let response: ListResponse = self
            .0
            .run_mobile_plugin("list", DeviceArgs { vendor_id, product_id })
            .map_err(plugin_err)?;
        Ok(response
            .devices
            .into_iter()
            .map(|d| UsbId {
                vendor_id: d.vendor_id,
                product_id: d.product_id,
                device_version: 0,
                serial: None,
            })
            .collect())
    }

    fn open(&self, vendor_id: u16, product_id: u16) -> Result<OwnedFd> {
        let response: OpenResponse = self
            .0
            .run_mobile_plugin("open", DeviceArgs { vendor_id, product_id })
            .map_err(plugin_err)?;
        // SAFETY: il plugin tiene aperta la connessione, quindi il descrittore è valido qui;
        // la copia resta valida anche quando il plugin la chiude.
        let fd = unsafe { BorrowedFd::borrow_raw(response.fd) };
        fd.try_clone_to_owned()
            .map_err(|e| Error::Usb(format!("dup of the USB file descriptor: {e}")))
    }
}

/// Plugin Tauri che registra `UsbPlugin` e lo rende l'accesso USB di h6022-usb.
pub fn init() -> TauriPlugin<Wry> {
    Builder::new("usb")
        .setup(|_app, api| {
            let handle = api.register_android_plugin("dev.h6022.oscilloscope", "UsbPlugin")?;
            let _ = PLUGIN.set(handle.clone());
            set_android_usb(Box::new(PluginUsb(handle)));
            Ok(())
        })
        .build()
}
