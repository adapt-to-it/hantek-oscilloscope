//! Sorgente di campioni: il dispositivo reale o il simulatore.

use h6022_usb::{AcquisitionConfig, Block, Calibration};

use crate::types::CoreResult;

pub trait SampleSource: Send {
    /// Applica la configurazione e riavvia l'acquisizione. Gli indici ripartono da 0.
    fn configure(&mut self, config: &AcquisitionConfig) -> CoreResult<()>;

    /// Blocca fino al prossimo blocco di codici ADC. Riusa i buffer di `out`.
    fn read(&mut self, out: &mut Block) -> CoreResult<()>;

    /// Converte i codici in volt per canale e portata.
    fn calibration(&self) -> Calibration;

    /// Ferma l'acquisizione.
    fn stop(&mut self) -> CoreResult<()>;
}
