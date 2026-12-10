use std::fmt;

/// A user-correctable validation problem in a request payload.
#[derive(Debug, Clone)]
pub struct ValidationError(pub String);

impl fmt::Display for ValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ValidationError {}

/// A record referenced by a request does not exist.
#[derive(Debug, Clone)]
pub struct NotFoundError(pub String);

impl fmt::Display for NotFoundError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for NotFoundError {}

pub fn validation(message: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(ValidationError(message.into()))
}

pub fn not_found(message: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(NotFoundError(message.into()))
}

#[macro_export]
macro_rules! invalid {
    ($($arg:tt)*) => {
        return Err($crate::errors::validation(format!($($arg)*)))
    };
}

#[macro_export]
macro_rules! missing {
    ($($arg:tt)*) => {
        return Err($crate::errors::not_found(format!($($arg)*)))
    };
}
