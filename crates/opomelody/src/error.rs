use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("Bluetooth error: {0}")]
    Bluetooth(#[from] bluer::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("timed out waiting for {0}")]
    Timeout(String),
    #[error("command 0x{code:04X} rejected by the earbuds (status 0x{status:02X})")]
    Rejected { code: u16, status: u8 },
    #[error("connection closed by the earbuds")]
    ConnectionClosed,
    #[error("unexpected answer: {0}")]
    Protocol(String),
    #[error("{0}")]
    Unsupported(String),
}

pub type Result<T> = std::result::Result<T, Error>;
