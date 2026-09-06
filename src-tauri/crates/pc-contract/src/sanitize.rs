//! Санитизация текста агента и манифеста (§3.5): управляющие символы, переводы строк, лимит по символам.

/// Лимиты полей в символах.
pub mod limits {
    pub const STATUS_TEXT: usize = 40;
    pub const STATUS_DETAIL: usize = 200;
    pub const RESTART_HINT: usize = 300;
    pub const GUARD: usize = 120;
    pub const EVENT_TEXT: usize = 500;
    pub const EVENT_SRC: usize = 32;
    pub const ACTION_LABEL: usize = 60;
    pub const CONFIRM_BODY: usize = 500;
    pub const CONFIRM_VERB: usize = 30;
    pub const PROC: usize = 120;
    pub const COUNTER: usize = 80;
    pub const CELL: usize = 200;
    pub const VAR_META: usize = 120;
    pub const VAR_NAME: usize = 120;
    pub const MANIFEST_NAME: usize = 80;
    pub const ACTION_ID: usize = 120;
    pub const DEDUPE: usize = 120;
    pub const JOB_OUTPUT: usize = 8192;
    pub const REASON: usize = 120;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sanitized {
    pub text: String,
    pub truncated: bool,
}

/// Удалить C0/C1 (табуляция → пробел), переводы строк → ` · `, trim, обрезать по границе символов до `limit` с `…`.
pub fn sanitize_text(s: &str, limit: usize) -> Sanitized {
    let mut out = String::with_capacity(s.len().min(limit * 4 + 8));
    let mut pending_break = false;
    for c in s.chars() {
        let code = c as u32;
        if c == '\n' || c == '\r' {
            pending_break = true;
            continue;
        }
        if c == '\t' {
            out.push(' ');
            continue;
        }
        if code < 0x20 || (0x7f..0xa0).contains(&code) {
            continue;
        }
        if pending_break {
            if !out.is_empty() {
                out.push_str(" · ");
            }
            pending_break = false;
        }
        out.push(c);
    }
    let trimmed = out.trim();
    let mut truncated = false;
    let text = if limit > 0 && trimmed.chars().count() > limit {
        truncated = true;
        let keep: String = trimmed.chars().take(limit.saturating_sub(1)).collect();
        format!("{}…", keep.trim_end())
    } else {
        trimmed.to_string()
    };
    Sanitized { text, truncated }
}

/// Только для однострочных идентификаторов: C0/C1 удаляются целиком, без ` · `.
pub fn sanitize_ident(s: &str, limit: usize) -> Sanitized {
    let cleaned: String = s.chars().filter(|c| { let u = *c as u32; u >= 0x20 && !(0x7f..0xa0).contains(&u) }).collect();
    sanitize_text(&cleaned, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_and_newlines() {
        let s = sanitize_text("a\u{0}b\tc\n\nd\r\ne\u{85}", 100);
        assert_eq!(s.text, "ab c · d · e");
        assert!(!s.truncated);
    }

    #[test]
    fn truncation_on_char_boundary() {
        let s = sanitize_text(&"я".repeat(50), 10);
        assert_eq!(s.text.chars().count(), 10);
        assert!(s.text.ends_with('…'));
        assert!(s.truncated);
        let cyr = "абвгдеёжзийклмнопрстуфхцч"; // 25 кириллических букв
        let h = sanitize_text(cyr, 24);
        assert_eq!(h.text.chars().count(), 24);
    }

    #[test]
    fn trim_and_no_limit() {
        assert_eq!(sanitize_text("  x  ", 0).text, "x");
        assert_eq!(sanitize_text("\n\nx\n", 5).text, "x");
    }
}
