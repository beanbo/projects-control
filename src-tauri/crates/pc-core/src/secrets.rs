//! Секреты: токены агентов в Windows Credential Manager (`ProjectsControl/<module_id>`), §3.12.
//! Значение живёт в `SecretString`; в лог — только факт «токен найден/нет».

use secrecy::SecretString;

pub const SERVICE: &str = "ProjectsControl";

fn entry(module_id: &str) -> Result<keyring::Entry, String> {
    let target = format!("{SERVICE}/{module_id}");
    keyring::Entry::new_with_target(&target, SERVICE, module_id).map_err(|e| e.to_string())
}

/// Ошибка чтения токена: `NotFound` — записи нет (штатно), `Unreadable` — запись есть, но не декодируется (D-5),
/// `Os` — keyring недоступен.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenError {
    NotFound,
    Unreadable(String),
    Os(String),
}

/// Чтение токена. Страховка D-5: если пароль не UTF-16LE (`BadEncoding`), сырой blob читается как UTF-8.
pub fn get_token(module_id: &str) -> Result<SecretString, TokenError> {
    let e = entry(module_id).map_err(TokenError::Os)?;
    match e.get_password() {
        Ok(p) => Ok(SecretString::from(p)),
        Err(keyring::Error::NoEntry) => Err(TokenError::NotFound),
        Err(keyring::Error::BadEncoding(_)) => match e.get_secret() {
            Ok(bytes) => decode_blob(&bytes)
                .map(SecretString::from)
                .ok_or_else(|| TokenError::Unreadable("blob не UTF-16LE и не UTF-8".into())),
            Err(err) => Err(TokenError::Os(err.to_string())),
        },
        Err(err) => Err(TokenError::Os(err.to_string())),
    }
}

/// Декодирование сырого blob: UTF-16LE (чётная длина, валидный) → иначе UTF-8 → иначе `None`.
pub fn decode_blob(bytes: &[u8]) -> Option<String> {
    if bytes.len().is_multiple_of(2) && !bytes.is_empty() {
        let u16s: Vec<u16> = bytes.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        if let Ok(s) = String::from_utf16(&u16s) {
            if !s.chars().any(|c| c == '\u{FFFD}' || (c as u32) < 0x20) {
                return Some(s);
            }
        }
    }
    std::str::from_utf8(bytes).ok().map(|s| s.trim_end_matches('\0').to_string())
}

/// Запись токена. Пустой/пробельный → `Err("invalid")` без записи.
pub fn set_token(module_id: &str, token: &str) -> Result<(), String> {
    let t = token.trim();
    if t.is_empty() {
        return Err("invalid".into());
    }
    entry(module_id)?.set_password(t).map_err(|e| e.to_string())
}

pub fn delete_token(module_id: &str) -> Result<(), String> {
    match entry(module_id)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use secrecy::ExposeSecret;

    #[test]
    fn decode_blob_utf16_and_utf8() {
        let utf16: Vec<u8> = "tok-1".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(decode_blob(&utf16).as_deref(), Some("tok-1"));
        assert_eq!(decode_blob("tok-2".as_bytes()).as_deref(), Some("tok-2"));
        assert_eq!(decode_blob(&[0xff, 0xfe, 0xff, 0xff, 0xd8, 0xd8]), None);
    }

    /// Спайк keyring (шаг 0.5): set → get на реальном Credential Manager.
    /// `cargo test -p pc-core keyring_roundtrip -- --ignored`.
    #[test]
    #[ignore]
    fn keyring_roundtrip() {
        let id = "pc-spike-test";
        set_token(id, "  spike-value-42  ").unwrap();
        let got = get_token(id).unwrap();
        assert_eq!(got.expose_secret(), "spike-value-42");
        assert_eq!(set_token(id, "   "), Err("invalid".to_string()));
        delete_token(id).unwrap();
        assert!(matches!(get_token(id), Err(TokenError::NotFound)));
    }
}
