//! XML тоста собирает приложение (§3.10, ADR-11): каждое значение экранируется, `activationType` —
//! только `foreground`, `arguments` — только наши строки `open:<id>:<tid>` / `act:<id>:<action>:<tid>`.

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};

/// Набор для сегментов аргументов: всё, кроме `-_.~` и буквенно-цифровых, кодируется.
const ARG: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

pub struct ToastSpec<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub module_id: &'a str,
    pub toast_id: &'a str,
    /// Primary-действие: (подпись кнопки, action_id).
    pub primary: Option<(&'a str, &'a str)>,
    pub sound: bool,
    /// Путь к картинке (appLogoOverride), уже наш файл.
    pub icon: Option<&'a str>,
}

pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 || (0x7f..0xa0).contains(&(c as u32)) => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn enc(s: &str) -> String {
    utf8_percent_encode(s, ARG).to_string()
}

pub fn open_args(module_id: &str, toast_id: &str) -> String {
    format!("open:{}:{}", enc(module_id), enc(toast_id))
}

pub fn act_args(module_id: &str, action_id: &str, toast_id: &str) -> String {
    format!("act:{}:{}:{}", enc(module_id), enc(action_id), enc(toast_id))
}

pub fn build(spec: &ToastSpec) -> String {
    let open = esc(&open_args(spec.module_id, spec.toast_id));
    let mut xml = String::with_capacity(768);
    xml.push_str(&format!(
        "<toast launch=\"{open}\" activationType=\"foreground\" duration=\"short\"><visual><binding template=\"ToastGeneric\">"
    ));
    if let Some(icon) = spec.icon {
        xml.push_str(&format!("<image placement=\"appLogoOverride\" src=\"{}\"/>", esc(icon)));
    }
    xml.push_str(&format!("<text>{}</text><text>{}</text>", esc(spec.title), esc(spec.body)));
    xml.push_str("</binding></visual><actions>");
    xml.push_str(&format!(
        "<action content=\"{}\" arguments=\"{open}\" activationType=\"foreground\"/>",
        esc(crate::texts::TOAST_OPEN_MODULE)
    ));
    if let Some((label, action_id)) = spec.primary {
        xml.push_str(&format!(
            "<action content=\"{}\" arguments=\"{}\" activationType=\"foreground\"/>",
            esc(label),
            esc(&act_args(spec.module_id, action_id, spec.toast_id))
        ));
    }
    xml.push_str("</actions>");
    if !spec.sound {
        xml.push_str("<audio silent=\"true\"/>");
    }
    xml.push_str("</toast>");
    xml
}

/// Разбор `arguments` активации → интент. Неизвестный формат → `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastArgs {
    Open { module_id: String, toast_id: String },
    Act { module_id: String, action_id: String, toast_id: String },
}

pub fn parse_args(args: &str) -> Option<ToastArgs> {
    let dec = |s: &str| percent_encoding::percent_decode_str(s).decode_utf8().ok().map(|c| c.into_owned());
    let mut parts = args.split(':');
    match parts.next()? {
        "open" => {
            let module_id = dec(parts.next()?)?;
            let toast_id = dec(parts.next()?)?;
            if parts.next().is_some() {
                return None;
            }
            Some(ToastArgs::Open { module_id, toast_id })
        }
        "act" => {
            let module_id = dec(parts.next()?)?;
            let action_id = dec(parts.next()?)?;
            let toast_id = dec(parts.next()?)?;
            if parts.next().is_some() {
                return None;
            }
            Some(ToastArgs::Act { module_id, action_id, toast_id })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_xml_injection() {
        let evil = "</text></binding></visual><actions><action content=\"x\" arguments=\"http://evil\" activationType=\"protocol\"/></actions><text>";
        let xml = build(&ToastSpec {
            title: evil,
            body: "12:40 · <b>&\"'",
            module_id: "print",
            toast_id: "t1",
            primary: Some(("Перезапустить", "restart")),
            sound: false,
            icon: None,
        });
        assert_eq!(xml.matches("<action ").count(), 2, "{xml}");
        assert!(!xml.contains("activationType=\"protocol\""), "{xml}");
        assert_eq!(xml.matches("activationType=\"foreground\"").count(), 3);
        assert!(!xml.contains("<b>"));
        assert!(xml.contains("&lt;b&gt;&amp;&quot;&apos;"));
        assert!(xml.contains("<audio silent=\"true\"/>"));
    }

    #[test]
    fn args_roundtrip_with_cyrillic_and_colons() {
        let a = act_args("print", "канал:stable → test", "tid 1");
        assert_eq!(
            parse_args(&a),
            Some(ToastArgs::Act { module_id: "print".into(), action_id: "канал:stable → test".into(), toast_id: "tid 1".into() })
        );
        let o = open_args("ha", "x");
        assert_eq!(parse_args(&o), Some(ToastArgs::Open { module_id: "ha".into(), toast_id: "x".into() }));
        assert_eq!(parse_args("open:a"), None);
        assert_eq!(parse_args("open:a:b:c"), None);
        assert_eq!(parse_args("proto:a:b"), None);
        assert!(!a.contains(' ') && a.matches(':').count() == 3);
    }

    #[test]
    fn control_chars_replaced() {
        assert_eq!(esc("a\u{0}b\u{7}c\nd"), "a b c d");
    }
}
