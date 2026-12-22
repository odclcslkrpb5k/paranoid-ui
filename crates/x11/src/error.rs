use std::fmt;

use x11rb::errors::{ConnectError, ConnectionError, ReplyError, ReplyOrIdError};
use x11rb::x11_utils::X11Error;

#[derive(Debug)]
pub enum Error {
    /// No X server answered: `DISPLAY` is unset or wrong, or access was refused.
    Connect(ConnectError),
    /// The connection to the X server ended.
    Lost(ConnectionError),
    /// The X server refused a request.
    Refused(Box<X11Error>),
    /// The screen's pixels are not 24-bit colour in little-endian 32-bit words.
    PixelFormat,
    /// Waiting for events failed.
    Wait(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connect(why) => write!(f, "cannot reach the X server: {why}"),
            Self::Lost(why) => write!(f, "lost the X server: {why}"),
            Self::Refused(why) => write!(f, "the X server refused a request: {why:?}"),
            Self::PixelFormat => f.write_str("the screen is not 24-bit little-endian true colour"),
            Self::Wait(why) => write!(f, "cannot wait for events: {why}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Connect(why) => Some(why),
            Self::Lost(why) => Some(why),
            Self::Wait(why) => Some(why),
            Self::Refused(_) | Self::PixelFormat => None,
        }
    }
}

impl From<ConnectError> for Error {
    fn from(why: ConnectError) -> Self {
        Self::Connect(why)
    }
}

impl From<ConnectionError> for Error {
    fn from(why: ConnectionError) -> Self {
        Self::Lost(why)
    }
}

impl From<ReplyError> for Error {
    fn from(why: ReplyError) -> Self {
        match why {
            ReplyError::ConnectionError(why) => Self::Lost(why),
            ReplyError::X11Error(why) => Self::Refused(Box::new(why)),
        }
    }
}

impl From<ReplyOrIdError> for Error {
    fn from(why: ReplyOrIdError) -> Self {
        match why {
            ReplyOrIdError::IdsExhausted => Self::Lost(ConnectionError::UnknownError),
            ReplyOrIdError::ConnectionError(why) => Self::Lost(why),
            ReplyOrIdError::X11Error(why) => Self::Refused(Box::new(why)),
        }
    }
}
