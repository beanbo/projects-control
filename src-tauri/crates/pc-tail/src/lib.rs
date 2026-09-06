//! pc-tail: чтение хвоста лога по байтам (Seek с конца, никогда весь файл), кодировка, уровни, схлопывание.

pub mod decode;
pub mod lines;
pub mod read;

use serde::{Deserialize, Serialize};

pub use decode::{decode, detect_encoding, Encoding};
pub use lines::parse_lines;
pub use read::{read_range, read_tail, RangeRequest, Tail, TailRequest, RANGE_BYTES, TAIL_BYTES};

/// Уровень строки лога.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
#[serde(rename_all = "lowercase")]
pub enum LineLevel {
    Ok,
    Warn,
    Err,
    Note,
}

/// Одна строка лога после разбора и схлопывания.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct LogLine {
    pub ts: Option<String>,
    pub level: LineLevel,
    pub text: String,
    pub repeat: u32,
}
