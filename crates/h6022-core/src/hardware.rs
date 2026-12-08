//! `SampleSource` sul dispositivo reale.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use h6022_usb::nusb_transport::{NusbBulk, NusbTransport};
use h6022_usb::{AcquisitionConfig, Block, Calibration, Channel, Hantek6022, Stream, StreamConfig};

use crate::source::SampleSource;
use crate::types::{CoreError, CoreResult};

/// Blocchi pronti che il lettore può accumulare se il motore rallenta: con trasferimenti da
/// 256 KB sono 16 MB, mezzo secondo a 32 MB/s, oltre la coda USB di 8 trasferimenti.
const READY_BLOCKS: usize = 64;

pub struct HardwareSource {
    device: Hantek6022<NusbTransport>,
    reader: Option<Reader>,
}

/// Thread che rimette in coda i trasferimenti USB senza aspettare il motore: un'elaborazione
/// lenta consuma i blocchi pronti invece di lasciare la FIFO del dispositivo senza buffer.
struct Reader {
    ready: Receiver<CoreResult<Block>>,
    /// Blocchi già consumati, restituiti al lettore per riusarne la memoria.
    spare: SyncSender<Block>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Reader {
    fn start(mut stream: Stream<NusbBulk>) -> Reader {
        let (ready_tx, ready) = mpsc::sync_channel(READY_BLOCKS);
        let (spare, spare_rx) = mpsc::sync_channel::<Block>(READY_BLOCKS);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let thread = thread::Builder::new().name("h6022-usb".into()).spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                let mut block = spare_rx.try_recv().unwrap_or_default();
                let result = match stream.next_block(&mut block) {
                    Ok(()) => Ok(block),
                    // Il motore riprova da solo quando non arriva niente.
                    Err(h6022_usb::Error::Timeout) => continue,
                    Err(e) => Err(e.into()),
                };
                let failed = result.is_err();
                if ready_tx.send(result).is_err() || failed {
                    break;
                }
            }
        })
        .expect("spawn the USB thread");
        Reader {
            ready,
            spare,
            stop,
            thread: Some(thread),
        }
    }

    fn read(&self, out: &mut Block) -> CoreResult<()> {
        match self.ready.recv_timeout(Duration::from_secs(1)) {
            Ok(Ok(block)) => {
                let used = std::mem::replace(out, block);
                // Con la coda dei ricambi piena il blocco si libera: nessuna attesa.
                let _ = self.spare.try_send(used);
                Ok(())
            }
            Ok(Err(e)) => Err(e),
            Err(RecvTimeoutError::Timeout) => Err(h6022_usb::Error::Timeout.into()),
            Err(RecvTimeoutError::Disconnected) => Err(CoreError::Stopped),
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Libera un eventuale `send` bloccato sulla coda piena.
        while self.ready.try_recv().is_ok() {}
        if let Some(thread) = self.thread.take() {
            // Esce entro il timeout di una lettura USB.
            while !thread.is_finished() {
                while self.ready.try_recv().is_ok() {}
                thread::sleep(Duration::from_millis(1));
            }
            let _ = thread.join();
        }
    }
}

impl HardwareSource {
    /// Apre il dispositivo (carica il firmware se serve).
    pub fn open() -> CoreResult<HardwareSource> {
        Ok(HardwareSource {
            device: Hantek6022::open()?,
            reader: None,
        })
    }

    pub fn firmware_version(&self) -> u16 {
        self.device.firmware_version()
    }
}

impl SampleSource for HardwareSource {
    fn configure(&mut self, config: &AcquisitionConfig) -> CoreResult<()> {
        // Chiude la coda precedente prima di riconfigurare il dispositivo.
        self.reader = None;
        self.device.stop()?;
        self.device.set_sample_rate(config.sample_rate)?;
        self.device.set_channel_mode(config.mode)?;
        self.device
            .set_voltage_range(Channel::Ch1, config.range[0])?;
        self.device
            .set_voltage_range(Channel::Ch2, config.range[1])?;
        self.device.set_coupling(Channel::Ch1, config.coupling[0])?;
        self.device.set_coupling(Channel::Ch2, config.coupling[1])?;
        let stream_config = StreamConfig::for_rate(config.sample_rate, config.mode);
        self.reader = Some(Reader::start(self.device.start_stream(stream_config)?));
        Ok(())
    }

    fn read(&mut self, out: &mut Block) -> CoreResult<()> {
        // Senza stream il dispositivo non sta acquisendo: non c'è configurazione attiva.
        self.reader.as_ref().ok_or(CoreError::Stopped)?.read(out)
    }

    fn calibration(&self) -> Calibration {
        self.device.calibration().clone()
    }

    fn stop(&mut self) -> CoreResult<()> {
        self.reader = None;
        self.device.stop()?;
        Ok(())
    }
}

/// Richiedono l'Hantek collegato: `cargo test -p h6022-core --lib -- --ignored device_tests`.
#[cfg(test)]
mod device_tests {
    use std::time::{Duration, Instant};

    use h6022_usb::{ChannelMode, Coupling, SampleRate, VoltageRange};

    use super::*;

    #[test]
    #[ignore]
    fn hardware_reads_blocks_at_slow_rates() {
        let mut source = HardwareSource::open().expect("apertura");
        for rate in [SampleRate(102), SampleRate(110)] {
            source
                .configure(&AcquisitionConfig {
                    sample_rate: rate,
                    mode: ChannelMode::Dual,
                    range: [VoltageRange::V5; 2],
                    coupling: [Coupling::Dc; 2],
                })
                .expect("configure");
            let mut block = Block::default();
            let started = Instant::now();
            source.read(&mut block).expect("read");
            assert!(!block.ch1.is_empty() && block.ch1.len() == block.ch2.len());
            // Un trasferimento dura circa 40 ms: il primo blocco arriva ben prima del timeout.
            assert!(
                started.elapsed() < Duration::from_millis(500),
                "{rate:?}: {:?}",
                started.elapsed()
            );
        }
        source.stop().expect("stop");
    }
}
