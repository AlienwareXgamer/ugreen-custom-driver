pub mod opcodes;
pub mod rcsp;
pub mod sdk;
pub mod state;
pub mod ug1;

use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProtoError {
    #[error("frame too short: expected at least {expected} bytes, got {actual}")]
    FrameTooShort { expected: usize, actual: usize },

    #[error("invalid frame header or trailer")]
    InvalidFraming,

    #[error("checksum mismatch: expected 0x{expected:02X}, got 0x{actual:02X}")]
    ChecksumMismatch { expected: u8, actual: u8 },

    #[error("length mismatch: declared {declared} bytes, available {available}")]
    LengthMismatch { declared: usize, available: usize },

    #[error("opcode '{0}' is not verified for write transmission")]
    UnverifiedOpcode(String),

    #[error("unknown opcode '{0}'")]
    UnknownOpcode(String),

    #[error("invalid ANC level {0}; expected 1..=5")]
    InvalidAncLevel(u8),

    #[error("JSON parse error: {0}")]
    Json(String),

    #[error("invalid device profile schema: {0}")]
    InvalidSchema(String),
}
