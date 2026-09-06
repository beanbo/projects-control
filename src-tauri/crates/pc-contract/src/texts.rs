//! Строки, порождаемые слоем контракта (дефолты ACL). Остальные строки ядра — `pc-core::texts`.

use crate::model::Status5;

/// `status_text` по умолчанию, если агент его не прислал.
pub fn default_status_text(s: Status5) -> &'static str {
    match s {
        Status5::Err => "Сбой",
        Status5::Degraded => "Работает с проблемами",
        Status5::Suspect => "Подозрение",
        Status5::Ok => "В сети",
        Status5::Idle => "Остановлен",
    }
}

pub fn confirm_missing_body(label: &str) -> String {
    format!("{label}: последствия агент не описал")
}
