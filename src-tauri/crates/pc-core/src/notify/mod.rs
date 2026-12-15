//! Уведомления (§3.10): политика показа, ключ дедупликации, seen/toasted.

pub mod policy;
pub(crate) mod checks;

pub use policy::{cooldown_window, decide, BudgetState, Decision, Phase, PolicyInput, Source};

/// Ключ дедупликации: `dedupe ?? "#" + blake3_16(normalize(text))` (STAB2-3). Один для seen и cooldown.
pub fn key_of(dedupe: Option<&str>, text: &str) -> String {
    match dedupe {
        Some(d) if !d.is_empty() => d.to_string(),
        _ => {
            let norm = normalize_text(text);
            let hash = blake3::hash(norm.as_bytes());
            let hex: String = hash.as_bytes()[..8].iter().map(|b| format!("{b:02x}")).collect();
            format!("#{hex}")
        }
    }
}

/// Нормализация текста для хеша: цифры → `#`, схлопнуть пробелы (повторы с новым числом → один ключ).
fn normalize_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_space = false;
    for c in text.chars() {
        if c.is_ascii_digit() {
            out.push('#');
            prev_space = false;
        } else if c.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

/// seen-ключ `{ts}|{key}`.
pub fn seen_key(ts: &str, key: &str) -> String {
    format!("{ts}|{key}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedupe_wins_over_hash() {
        assert_eq!(key_of(Some("order:148"), "text"), "order:148");
    }

    #[test]
    fn repeats_with_new_numbers_same_key() {
        let a = key_of(None, "связи нет уже 620 мин (попытка 37720)");
        let b = key_of(None, "связи нет уже 999 мин (попытка 40001)");
        assert_eq!(a, b);
        assert!(a.starts_with('#') && a.len() == 17);
    }

    #[test]
    fn different_text_different_key() {
        assert_ne!(key_of(None, "заказ принят"), key_of(None, "бэкап готов"));
    }
}
