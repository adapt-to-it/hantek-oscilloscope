//! Trasporto USB reale su nusb, senza libusb: IOKit su macOS, usbfs su Linux, WinUSB su Windows.

use std::time::Duration;

use nusb::MaybeFuture;
use nusb::transfer::{Bulk, ControlIn, ControlOut, ControlType, In, Recipient, TransferError};

use crate::transport::{BulkSource, Transport};
use crate::{Error, Result};

const CONTROL_TIMEOUT: Duration = Duration::from_secs(2);

/// Dispositivo visto sul bus.
#[derive(Debug, Clone)]
pub struct UsbId {
    pub vendor_id: u16,
    pub product_id: u16,
    /// bcdDevice: per i firmware DSO6022BE e DSO6022BL è la versione del firmware.
    pub device_version: u16,
    pub serial: Option<String>,
}

pub struct NusbTransport {
    interface: nusb::Interface,
    id: UsbId,
}

fn usb_err(e: impl std::fmt::Display) -> Error {
    Error::Usb(e.to_string())
}

fn transfer_err(e: TransferError) -> Error {
    match e {
        TransferError::Cancelled => Error::Timeout,
        other => Error::Usb(other.to_string()),
    }
}

/// Elenca i dispositivi con il VID e il PID indicati.
#[cfg(not(target_os = "android"))]
pub fn list(vendor_id: u16, product_id: u16) -> Result<Vec<UsbId>> {
    let devices = nusb::list_devices().wait().map_err(usb_err)?;
    Ok(devices
        .filter(|d| d.vendor_id() == vendor_id && d.product_id() == product_id)
        .map(|d| UsbId {
            vendor_id: d.vendor_id(),
            product_id: d.product_id(),
            device_version: d.device_version(),
            serial: d.serial_number().map(str::to_owned),
        })
        .collect())
}

/// Reset della porta USB: il dispositivo ripete l'enumerazione, il firmware in RAM resta.
/// macOS rifiuta il reset con un'interfaccia reclamata, quindi apre il dispositivo senza reclamarla.
#[cfg(not(target_os = "android"))]
pub fn reset(vendor_id: u16, product_id: u16) -> Result<()> {
    let info = nusb::list_devices()
        .wait()
        .map_err(usb_err)?
        .find(|d| d.vendor_id() == vendor_id && d.product_id() == product_id)
        .ok_or(Error::NotFound)?;
    info.open()
        .wait()
        .map_err(usb_err)?
        .reset()
        .wait()
        .map_err(usb_err)
}

// Android non permette di enumerare il bus USB: i dispositivi arrivano da UsbManager e l'apertura
// restituisce un file descriptor (nusb::Device::from_fd). L'app registra l'accesso con `set_android_usb`.
// Ogni dispositivo, anche dopo la rienumerazione col firmware, richiede il permesso dell'utente.

/// Accesso all'USB su Android, fornito dall'app (UsbManager tramite il plugin Kotlin).
#[cfg(target_os = "android")]
pub trait AndroidUsb: Send + Sync {
    /// Dispositivi collegati con VID e PID indicati. Senza permesso: niente numero di serie.
    fn list(&self, vendor_id: u16, product_id: u16) -> Result<Vec<UsbId>>;
    /// Chiede il permesso se manca, apre il primo dispositivo con VID e PID indicati
    /// e ne restituisce un file descriptor proprio (duplicato).
    fn open(&self, vendor_id: u16, product_id: u16) -> Result<std::os::fd::OwnedFd>;
}

#[cfg(target_os = "android")]
static ANDROID_USB: std::sync::OnceLock<Box<dyn AndroidUsb>> = std::sync::OnceLock::new();

/// Registra l'accesso all'USB di Android. Vale la prima registrazione.
#[cfg(target_os = "android")]
pub fn set_android_usb(usb: Box<dyn AndroidUsb>) {
    let _ = ANDROID_USB.set(usb);
}

/// Senza accesso registrato il bus risulta vuoto.
#[cfg(target_os = "android")]
pub fn list(vendor_id: u16, product_id: u16) -> Result<Vec<UsbId>> {
    match ANDROID_USB.get() {
        Some(usb) => usb.list(vendor_id, product_id),
        None => Ok(Vec::new()),
    }
}

#[cfg(target_os = "android")]
fn open_android(vendor_id: u16, product_id: u16) -> Result<nusb::Device> {
    let fd = ANDROID_USB
        .get()
        .ok_or(Error::NotFound)?
        .open(vendor_id, product_id)?;
    nusb::Device::from_fd(fd).wait().map_err(usb_err)
}

#[cfg(target_os = "android")]
pub fn reset(vendor_id: u16, product_id: u16) -> Result<()> {
    open_android(vendor_id, product_id)?
        .reset()
        .wait()
        .map_err(usb_err)
}

impl NusbTransport {
    #[cfg(target_os = "android")]
    pub fn open(vendor_id: u16, product_id: u16) -> Result<Self> {
        let device = open_android(vendor_id, product_id)?;
        let desc = device.device_descriptor();
        let id = UsbId {
            vendor_id: desc.vendor_id(),
            product_id: desc.product_id(),
            device_version: desc.device_version(),
            serial: None,
        };
        Self::claim(device, id)
    }

    /// Apre il primo dispositivo con VID e PID indicati e reclama l'interfaccia 0.
    #[cfg(not(target_os = "android"))]
    pub fn open(vendor_id: u16, product_id: u16) -> Result<Self> {
        let info = nusb::list_devices()
            .wait()
            .map_err(usb_err)?
            .find(|d| d.vendor_id() == vendor_id && d.product_id() == product_id)
            .ok_or(Error::NotFound)?;
        let id = UsbId {
            vendor_id: info.vendor_id(),
            product_id: info.product_id(),
            device_version: info.device_version(),
            serial: info.serial_number().map(str::to_owned),
        };
        let device = info.open().wait().map_err(usb_err)?;
        Self::claim(device, id)
    }

    /// Configura il dispositivo se serve e reclama l'interfaccia 0.
    fn claim(device: nusb::Device, id: UsbId) -> Result<Self> {
        // Su macOS il FX2 senza firmware può risultare non configurato: senza configurazione
        // l'interfaccia 0 non esiste. Su Windows la configura WinUSB e nusb non la cambia.
        #[cfg(not(windows))]
        if device
            .active_configuration()
            .map(|c| c.configuration_value())
            != Ok(1)
        {
            device.set_configuration(1).wait().map_err(usb_err)?;
        }
        let interface = device.claim_interface(0).wait().map_err(usb_err)?;
        Ok(Self { interface, id })
    }

    pub fn id(&self) -> &UsbId {
        &self.id
    }
}

impl Transport for NusbTransport {
    type Bulk = NusbBulk;

    fn control_out(&self, request: u8, value: u16, index: u16, data: &[u8]) -> Result<()> {
        let setup = ControlOut {
            control_type: ControlType::Vendor,
            recipient: Recipient::Device,
            request,
            value,
            index,
            data,
        };
        self.interface
            .control_out(setup, CONTROL_TIMEOUT)
            .wait()
            .map_err(transfer_err)
    }

    fn control_in(&self, request: u8, value: u16, index: u16, len: u16) -> Result<Vec<u8>> {
        let setup = ControlIn {
            control_type: ControlType::Vendor,
            recipient: Recipient::Device,
            request,
            value,
            index,
            length: len,
        };
        self.interface
            .control_in(setup, CONTROL_TIMEOUT)
            .wait()
            .map_err(transfer_err)
    }

    fn open_bulk(
        &self,
        endpoint: u8,
        transfer_size: usize,
        queue_depth: usize,
    ) -> Result<NusbBulk> {
        let mut ep = self
            .interface
            .endpoint::<Bulk, In>(endpoint)
            .map_err(usb_err)?;
        // nusb richiede una lunghezza multipla della dimensione massima del pacchetto.
        let packet = ep.max_packet_size().max(1);
        let size = transfer_size.div_ceil(packet) * packet;
        // Buffer dello heap, non `ep.allocate`: su Linux questo dà memoria mappata dal kernel,
        // che sulle schede ARM non è nella cache. Leggerla costa 10-17 volte di più
        // (Orange Pi Lite 38 contro 360 MB/s, Rock 3A 113 contro 1500) e a due canali sopra
        // i 16 MS/s il lettore USB satura un core. Fuori da Linux `allocate` è già `Buffer::new`.
        for _ in 0..queue_depth.max(1) {
            ep.submit(nusb::transfer::Buffer::new(size));
        }
        Ok(NusbBulk { ep })
    }
}

pub struct NusbBulk {
    ep: nusb::Endpoint<Bulk, In>,
}

impl BulkSource for NusbBulk {
    fn read_into(&mut self, out: &mut Vec<u8>, timeout: Duration) -> Result<usize> {
        let completion = self.ep.wait_next_complete(timeout).ok_or(Error::Timeout)?;
        let n = completion.actual_len;
        out.extend_from_slice(&completion.buffer[..n]);
        let status = completion.status;
        let mut buf = completion.buffer;
        let size = buf.requested_len();
        buf.clear();
        buf.set_requested_len(size);
        self.ep.submit(buf);
        status.map_err(transfer_err)?;
        Ok(n)
    }

    fn discard_stale(&mut self, quiet: Duration) -> Result<usize> {
        self.discard(quiet)
    }
}

impl NusbBulk {
    fn discard(&mut self, quiet: Duration) -> Result<usize> {
        let mut sink = Vec::new();
        let mut total = 0;
        loop {
            sink.clear();
            match self.read_into(&mut sink, quiet) {
                Ok(n) => total += n,
                Err(Error::Timeout) => return Ok(total),
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for NusbBulk {
    fn drop(&mut self) {
        self.ep.cancel_all();
    }
}
