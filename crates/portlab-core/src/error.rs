use crate::types::ErrorCode;
use serde::{Serialize, Serializer};
use std::fmt;

/// Error carried across the core and to the UI. `code` drives the friendly,
/// translated message in the frontend; `message` is the technical detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub code: ErrorCode,
    pub message: String,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidInput, message)
    }
    pub fn invalid_config(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidConfig, message)
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, message)
    }
    pub fn other(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Other, message)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for Error {}

/// Serialized to the UI as `{ "code": "portBusy", "message": "..." }`.
impl Serialize for Error {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("Error", 2)?;
        st.serialize_field("code", &self.code)?;
        st.serialize_field("message", &self.message)?;
        st.end()
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        use std::io::ErrorKind as K;
        let code = match e.kind() {
            K::NotFound => ErrorCode::NotFound,
            K::PermissionDenied => ErrorCode::PermissionDenied,
            K::ConnectionRefused => ErrorCode::ConnectionRefused,
            K::ConnectionReset | K::ConnectionAborted | K::BrokenPipe | K::NotConnected => {
                ErrorCode::Disconnected
            }
            K::AddrInUse => ErrorCode::AddressInUse,
            K::TimedOut => ErrorCode::Timeout,
            K::HostUnreachable | K::NetworkUnreachable => ErrorCode::HostUnreachable,
            K::ResourceBusy => ErrorCode::PortBusy,
            K::InvalidInput | K::InvalidData => ErrorCode::InvalidInput,
            _ => ErrorCode::Io,
        };
        Error::new(code, e.to_string())
    }
}

impl From<serialport::Error> for Error {
    fn from(e: serialport::Error) -> Self {
        use serialport::ErrorKind as K;
        let msg = e.to_string();
        let lower = msg.to_lowercase();
        let code = match e.kind() {
            K::NoDevice => ErrorCode::NotFound,
            K::InvalidInput => ErrorCode::InvalidConfig,
            K::Io(kind) => Error::from(std::io::Error::from(kind)).code,
            K::Unknown => ErrorCode::Other,
        };
        // Drivers report "busy"/"access denied" inconsistently across OSes.
        // serialport reports a held lock ("Unable to acquire exclusive lock") as NoDevice.
        let code = if lower.contains("busy")
            || lower.contains("in use")
            || lower.contains("acquire") && lower.contains("lock")
        {
            ErrorCode::PortBusy
        } else if lower.contains("access is denied") || lower.contains("permission") {
            if cfg!(windows) {
                // On Windows "Access is denied" almost always means another app holds the port.
                ErrorCode::PortBusy
            } else {
                ErrorCode::PermissionDenied
            }
        } else {
            code
        };
        Error::new(code, msg)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::invalid_config(e.to_string())
    }
}

impl From<regex::Error> for Error {
    fn from(e: regex::Error) -> Self {
        Error::invalid_input(e.to_string())
    }
}
