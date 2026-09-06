//! Кодировка — решение на файл с отложенным закреплением (§3.9, ADR-17).

use encoding_rs::WINDOWS_1251;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// Пока не встречен ни один не-ASCII байт — доказательств нет.
    Undecided,
    Utf8,
    Cp1251,
}

/// Подсчёт невалидных UTF-8 последовательностей и валидных многобайтовых → решение (§3.9).
pub fn detect_encoding(bytes: &[u8]) -> Encoding {
    let mut invalid = 0usize; // невалидные UTF-8 стартовые последовательности
    let mut multibyte = 0usize; // валидные многобайтовые UTF-8
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b < 0x80 {
            i += 1;
            continue;
        }
        let need = if b >= 0xF0 {
            3
        } else if b >= 0xE0 {
            2
        } else if b >= 0xC0 {
            1
        } else {
            // продолжение без старта
            invalid += 1;
            i += 1;
            continue;
        };
        // проверить продолжения
        let mut ok = i + need < bytes.len();
        if ok {
            for k in 1..=need {
                if bytes[i + k] & 0xC0 != 0x80 {
                    ok = false;
                    break;
                }
            }
        } else if i + need >= bytes.len() {
            // хвост оборван на границе чанка — не считаем ни туда, ни сюда
            break;
        }
        if ok {
            multibyte += 1;
            i += need + 1;
        } else {
            invalid += 1;
            i += 1;
        }
    }
    if multibyte == 0 && invalid < 2 {
        // Чистый ASCII или одиночная битая последовательность — доказательств нет (PRAC3-6).
        Encoding::Undecided
    } else if invalid == 0 {
        Encoding::Utf8
    } else if invalid >= 2 && invalid >= multibyte {
        Encoding::Cp1251
    } else {
        Encoding::Utf8 // lossy
    }
}

/// Декодировать байты в строку по решению. `Undecided` → как UTF-8 lossy (по факту это ASCII).
pub fn decode(bytes: &[u8], enc: Encoding) -> String {
    match enc {
        Encoding::Cp1251 => WINDOWS_1251.decode(bytes).0.into_owned(),
        Encoding::Utf8 | Encoding::Undecided => String::from_utf8_lossy(bytes).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_is_undecided() {
        assert_eq!(detect_encoding(b"hello world 123"), Encoding::Undecided);
    }

    #[test]
    fn utf8_cyrillic() {
        assert_eq!(detect_encoding("привет мир".as_bytes()), Encoding::Utf8);
    }

    #[test]
    fn cp1251_detected() {
        // «привет» в cp1251 — все байты 0xE0.. без валидных UTF-8 многобайтовых.
        let (bytes, _, _) = WINDOWS_1251.encode("связи нет уже долго, привет мир");
        assert_eq!(detect_encoding(&bytes), Encoding::Cp1251);
    }

    #[test]
    fn single_invalid_stays_undecided() {
        // один битый байт среди ASCII, без многобайтовых → недостаточно для cp1251
        assert_eq!(detect_encoding(b"abc\xE0def only ascii"), Encoding::Undecided);
    }
}
