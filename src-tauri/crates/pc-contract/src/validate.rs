//! Валидация значения переменной по `type` (§4.6): те же правила, что в `src/lib/validation.ts`;
//! общий файл кейсов `tests/fixtures/validation-cases.json`.

pub fn validate(vtype: &str, value: &str) -> Result<(), String> {
    let v = value.trim();
    if v.is_empty() {
        return Err("пустое значение".into());
    }
    let t = vtype.trim();
    if let Some(list) = t.strip_prefix("enum:") {
        let opts: Vec<&str> = list.split('|').filter(|s| !s.is_empty()).collect();
        if opts.contains(&v) {
            return Ok(());
        }
        return Err(format!("одно из: {}", opts.join(", ")));
    }
    match t {
        "int" => {
            if v.parse::<i64>().is_ok() && v.chars().all(|c| c.is_ascii_digit() || c == '-') {
                Ok(())
            } else {
                Err("ожидается целое число".into())
            }
        }
        "bool" => {
            if v == "true" || v == "false" {
                Ok(())
            } else {
                Err("ожидается true / false".into())
            }
        }
        "url" => {
            let ok = (v.starts_with("http://") || v.starts_with("https://")) && v.len() > 8 && !v.chars().any(char::is_whitespace);
            if ok {
                Ok(())
            } else {
                Err("ожидается https://…".into())
            }
        }
        "chat_id" => {
            let digits = v.strip_prefix('-').unwrap_or(v);
            if !digits.is_empty() && digits.len() <= 20 && digits.chars().all(|c| c.is_ascii_digit()) {
                Ok(())
            } else {
                Err("ожидается id чата (число)".into())
            }
        }
        "path" => {
            if v.chars().any(|c| c == '\0' || c == '\n' || c == '\r') {
                Err("ожидается путь".into())
            } else {
                Ok(())
            }
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Case {
        #[serde(rename = "type")]
        vtype: String,
        value: String,
        ok: bool,
        #[serde(default)]
        hint: Option<String>,
    }

    #[test]
    fn shared_cases() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../tests/fixtures/validation-cases.json");
        let text = std::fs::read_to_string(path).expect("validation-cases.json");
        let cases: Vec<Case> = serde_json::from_str(&text).unwrap();
        assert!(cases.len() >= 20);
        for c in cases {
            let r = validate(&c.vtype, &c.value);
            assert_eq!(r.is_ok(), c.ok, "type={} value={:?} → {:?}", c.vtype, c.value, r);
            if let (Err(h), Some(exp)) = (&r, &c.hint) {
                assert_eq!(h, exp, "hint для type={} value={:?}", c.vtype, c.value);
            }
        }
    }
}
