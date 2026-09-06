//! Разбор строк лога: уровень, префикс времени, `filter_out`, схлопывание смежных повторов (§3.9, ADR-3).

use regex::Regex;
use std::sync::OnceLock;

use crate::{LineLevel, LogLine};

fn level_of(s: &str) -> LineLevel {
    let head: String = s.chars().take(64).collect::<String>().to_uppercase();
    if head.contains("ERROR") || head.contains("ERR ") || head.contains("CRITICAL") || head.contains("FATAL") || head.contains("TRACEBACK") {
        LineLevel::Err
    } else if head.contains("WARN") {
        LineLevel::Warn
    } else if head.contains("DEBUG") || head.contains("TRACE") {
        LineLevel::Note
    } else {
        LineLevel::Ok
    }
}

/// Распознать и вырезать префикс времени. Возвращает (Option<ts>, остаток).
fn split_ts(s: &str) -> (Option<String>, &str) {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r"^\s*(\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:?\d{2})?|\d{2}\.\d{2}(?:\.\d{4})? \d{2}:\d{2}(?::\d{2})?|\d{2}:\d{2}:\d{2}|\d{8}\.\d{6})\s+",
        )
        .unwrap()
    });
    if let Some(m) = re.find(s) {
        let ts = s[m.start()..m.end()].trim().to_string();
        (Some(ts), &s[m.end()..])
    } else {
        (None, s)
    }
}

/// Ключ схлопывания: текст без префикса времени, цифровые последовательности → `#`.
fn collapse_key(text: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\d+").unwrap());
    re.replace_all(text, "#").into_owned()
}

/// Разбор текста в строки: `filter_out` (подстрока, регистрозависимо), уровни, ts, схлопывание смежных повторов.
pub fn parse_lines(text: &str, filter_out: &[String]) -> Vec<LogLine> {
    let mut out: Vec<LogLine> = Vec::new();
    let mut last_key: Option<String> = None;
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.is_empty() {
            continue;
        }
        if filter_out.iter().any(|f| !f.is_empty() && line.contains(f.as_str())) {
            continue;
        }
        let (ts, rest) = split_ts(line);
        let text = rest.to_string();
        let key = collapse_key(&text);
        if last_key.as_deref() == Some(key.as_str()) {
            if let Some(last) = out.last_mut() {
                last.repeat += 1;
                last.ts = ts.clone().or(last.ts.take());
                last.text = text;
                last.level = level_of(line);
                continue;
            }
        }
        out.push(LogLine { ts, level: level_of(line), text, repeat: 1 });
        last_key = Some(key);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_and_ts() {
        let lines = parse_lines("2026-09-05T12:40:12+03:00 ERROR boom\n12:40:13 WARN careful\nplain info\n", &[]);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].level, LineLevel::Err);
        assert_eq!(lines[0].ts.as_deref(), Some("2026-09-05T12:40:12+03:00"));
        assert_eq!(lines[0].text, "ERROR boom");
        assert_eq!(lines[1].level, LineLevel::Warn);
        assert_eq!(lines[2].level, LineLevel::Ok);
    }

    #[test]
    fn filter_out_substring() {
        let lines = parse_lines("GET /health 200\nreal event\nGET /health 200\n", &["GET /health".to_string()]);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "real event");
    }

    #[test]
    fn collapse_adjacent_repeats() {
        let text = "12:00:01 связи нет (попытка 1)\n12:00:06 связи нет (попытка 2)\n12:00:11 связи нет (попытка 3)\nдругое\n";
        let lines = parse_lines(text, &[]);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].repeat, 3);
        assert_eq!(lines[1].text, "другое");
    }

    #[test]
    fn non_adjacent_not_collapsed() {
        let lines = parse_lines("a\nb\na\n", &[]);
        assert_eq!(lines.len(), 3);
    }
}
