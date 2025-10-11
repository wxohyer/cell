use std::time::Instant;

use crate::config::LogLevel;

#[derive(Debug)]
pub struct LogRecord {
    pub level: LogLevel,
    pub time: Instant,
    pub msg: String,
}

