/// Errori del driver.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("USB error: {0}")]
    Usb(String),
    #[error("USB timeout")]
    Timeout,
    #[error("no Hantek 6022BE or 6022BL found")]
    NotFound,
    #[error("invalid Intel HEX file at line {line}: {reason}")]
    InvalidHex { line: usize, reason: String },
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("unexpected response from the device: {0}")]
    Protocol(String),
}

pub type Result<T> = std::result::Result<T, Error>;
