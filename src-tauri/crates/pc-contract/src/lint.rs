//! Lint'ы нормализатора и загрузчика манифеста: отклонение от контракта, которое пережили (§3.5).

use serde::{Deserialize, Serialize};

/// Плейсхолдеры «нет данных» (сравнение без учёта регистра, после trim).
// compat: снять после принятия C1/C2 всеми агентами
pub const PLACEHOLDERS: &[&str] = &["", "—", "-", "нет", "none", "n/a", "null"];

pub fn is_placeholder(s: &str) -> bool {
    let t = s.trim().to_lowercase();
    PLACEHOLDERS.iter().any(|p| *p == t)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct Lint {
    pub code: String,
    pub field: String,
    /// Только для полей-дискриминаторов и только если значение похоже на перечисление; для `vars` — всегда `None`.
    pub sample: Option<String>,
}

impl Lint {
    pub fn new(code: &str, field: impl Into<String>) -> Lint {
        Lint { code: code.to_string(), field: field.into(), sample: None }
    }

    /// Lint с образцом значения дискриминатора (≤ 32 символов, `[A-Za-z0-9_:|.-]`), иначе без образца.
    pub fn with_sample(code: &str, field: impl Into<String>, value: &str) -> Lint {
        let ok = !value.is_empty()
            && value.len() <= 32
            && value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '|' | '.' | '-'));
        Lint { code: code.to_string(), field: field.into(), sample: if ok { Some(value.to_string()) } else { None } }
    }
}

/// Счётчик lint'ов по коду за сессию (таблица агентов: «контракт: N замечаний»).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(export))]
pub struct LintCount {
    pub code: String,
    pub count: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders() {
        assert!(is_placeholder(" — "));
        assert!(is_placeholder("Нет"));
        assert!(is_placeholder("N/A"));
        assert!(!is_placeholder("watchdog.py"));
    }

    #[test]
    fn sample_rules() {
        assert_eq!(Lint::with_sample("x", "f", "warn").sample.as_deref(), Some("warn"));
        assert_eq!(Lint::with_sample("x", "f", "enum:a|b").sample.as_deref(), Some("enum:a|b"));
        assert_eq!(Lint::with_sample("x", "f", "с пробелом").sample, None);
        assert_eq!(Lint::with_sample("x", "f", &"a".repeat(33)).sample, None);
    }
}
