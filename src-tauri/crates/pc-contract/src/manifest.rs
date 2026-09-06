//! Манифест `pc-module.json`: синтаксическая валидация (§3.2). Фатальны только `id`/`name`/`transport`;
//! необязательные фичи и логи деградируют по одному (lint). Существование путей здесь не проверяется.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::lint::Lint;
use crate::sanitize::{limits, sanitize_text};

pub const ID_MAX: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Transport {
    Http {
        /// База без завершающего `/`, только loopback.
        url: String,
        /// `"token"` → отправлять `X-PC-Token` (C20).
        auth: Option<String>,
    },
    File {
        /// Каталог агента после `env::expand`; `None` → умолчание ядра (`%LOCALAPPDATA%\ProjectsControl\agents\<id>`).
        dir: Option<PathBuf>,
        agent_account: Option<String>,
    },
    /// Агента ещё нет: модуль объявлен в планах (`planned: true`), опрашивать нечего.
    None,
}

impl Transport {
    pub fn kind(&self) -> &'static str {
        match self {
            Transport::Http { .. } => "http",
            Transport::File { .. } => "file",
            Transport::None => "none",
        }
    }
    pub fn auth_token(&self) -> bool {
        matches!(self, Transport::Http { auth: Some(a), .. } if a == "token")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollSec {
    pub status: Option<u32>,
    pub events: Option<u32>,
    pub data: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogSpec {
    pub name: String,
    /// Путь после `env::expand` (для HTTP приложение его не интерпретирует).
    pub path: String,
    pub filter_out: Vec<String>,
    /// `utf-8` | `cp1251` (C10).
    pub encoding: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketsSpec {
    pub dir: String,
    pub results_dir: String,
    pub repo: PathBuf,
    pub prompts: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub type_label: String,
    pub transport: Transport,
    pub poll_sec: PollSec,
    pub logs: Vec<LogSpec>,
    pub tickets: Option<TicketsSpec>,
    /// Модуль объявлен, но агента ещё нет: список дел, а не рабочий модуль.
    /// Ядро такой модуль не опрашивает и не шлёт по нему уведомлений.
    pub planned: bool,
}

/// Родовое описание фичи для проверки путей ядром (SPEC3-3): семантику знает только фича.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureDecl {
    pub name: &'static str,
    pub required_paths: Vec<PathBuf>,
    pub optional_paths: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManifestParseError {
    Json(String),
    Invalid(Vec<String>),
}

impl std::fmt::Display for ManifestParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ManifestParseError::Json(e) => write!(f, "JSON: {e}"),
            ManifestParseError::Invalid(v) => write!(f, "{}", v.join("; ")),
        }
    }
}

pub fn is_valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    id.len() <= ID_MAX && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// `%VAR%` → значение переменной окружения (неизвестные остаются как есть).
pub fn expand_env(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let name = &after[..end];
                match std::env::var(name) {
                    Ok(v) => out.push_str(&v),
                    Err(_) => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn has_parent_dir(p: &Path) -> bool {
    p.components().any(|c| matches!(c, Component::ParentDir))
}

fn is_unc(s: &str) -> bool {
    s.starts_with("\\\\") || s.starts_with("//")
}

/// Хост URL агента: только `127.0.0.1`, `localhost`, `[::1]`; схема только `http`.
pub fn loopback_base(url: &str) -> Result<String, String> {
    let u = url.trim();
    let Some(rest) = u.strip_prefix("http://") else {
        return Err("transport.url: только http://127.0.0.1|localhost|[::1]".into());
    };
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let host = if let Some(h) = authority.strip_prefix('[') {
        format!("[{}", h.split(']').next().unwrap_or(""))
    } else {
        authority.split(':').next().unwrap_or("").to_string()
    };
    if !matches!(host.to_ascii_lowercase().as_str(), "127.0.0.1" | "localhost" | "[::1") {
        return Err(format!("transport.url: хост «{host}» не loopback"));
    }
    if authority.contains('@') {
        return Err("transport.url: userinfo недопустим".into());
    }
    Ok(u.trim_end_matches('/').to_string())
}

/// Разбор и валидация текста манифеста. Фатальные ошибки → `Err`, локальные → lint'ы.
pub fn parse(text: &str) -> Result<(Manifest, Vec<Lint>), ManifestParseError> {
    let v: Value = serde_json::from_str(text).map_err(|e| ManifestParseError::Json(e.to_string()))?;
    let Value::Object(o) = v else {
        return Err(ManifestParseError::Invalid(vec!["манифест должен быть объектом".into()]));
    };
    let mut fatal: Vec<String> = Vec::new();
    let mut lints: Vec<Lint> = Vec::new();

    let id = o.get("id").and_then(|v| v.as_str()).map(str::trim).unwrap_or("").to_string();
    if !is_valid_id(&id) {
        fatal.push("id: латиница, цифры, `_`/`-`, до 64 символов, с буквы".into());
    }
    let name = o.get("name").and_then(|v| v.as_str()).map(|s| sanitize_text(s, limits::MANIFEST_NAME).text).unwrap_or_default();
    if name.is_empty() {
        fatal.push("name: пустое".into());
    }
    let type_label = o.get("type").and_then(|v| v.as_str()).map(|s| sanitize_text(s, limits::MANIFEST_NAME).text).unwrap_or_default();

    // Модуль «в планах»: объявлен, агента ещё нет. Транспорт для него необязателен —
    // опрашивать нечего, поэтому его отсутствие не фатально.
    let planned = o.get("planned").and_then(|v| v.as_bool()).unwrap_or(false);

    let transport = match o.get("transport").and_then(|v| v.as_object()) {
        None if planned => Some(Transport::None),
        None => {
            fatal.push("transport: отсутствует".into());
            None
        }
        Some(t) => match t.get("kind").and_then(|v| v.as_str()).unwrap_or("") {
            "http" => match loopback_base(t.get("url").and_then(|v| v.as_str()).unwrap_or("")) {
                Ok(url) => Some(Transport::Http { url, auth: t.get("auth").and_then(|v| v.as_str()).map(|s| s.trim().to_string()) }),
                Err(e) => {
                    fatal.push(e);
                    None
                }
            },
            "file" => {
                let dir = t.get("dir").and_then(|v| v.as_str()).map(|s| expand_env(s.trim())).filter(|s| !s.is_empty());
                let dir = match dir {
                    Some(d) => {
                        let p = PathBuf::from(&d);
                        if !p.is_absolute() || has_parent_dir(&p) {
                            fatal.push(format!("transport.dir: путь должен быть абсолютным без `..`: {d}"));
                        }
                        Some(p)
                    }
                    None => None,
                };
                let agent_account = t.get("agent_account").and_then(|v| v.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
                Some(Transport::File { dir, agent_account })
            }
            "none" => Some(Transport::None),
            other => {
                fatal.push(format!("transport.kind: неизвестен «{}»", sanitize_text(other, 32).text));
                None
            }
        },
    };
    if !fatal.is_empty() {
        return Err(ManifestParseError::Invalid(fatal));
    }
    let transport = transport.expect("checked");

    let mut poll_sec = PollSec::default();
    if let Some(p) = o.get("poll_sec").and_then(|v| v.as_object()) {
        for (key, slot) in [("status", &mut poll_sec.status), ("events", &mut poll_sec.events), ("data", &mut poll_sec.data)] {
            if let Some(n) = p.get(key).and_then(|v| v.as_f64()) {
                let mut n = n.max(0.0) as u32;
                if n < 5 {
                    lints.push(Lint::new("poll_clamped", format!("poll_sec.{key}")));
                    n = 5;
                }
                *slot = Some(n);
            }
        }
    }

    let mut logs: Vec<LogSpec> = Vec::new();
    if let Some(list) = o.get("logs").and_then(|v| v.as_array()) {
        for (i, l) in list.iter().enumerate() {
            let Some(lo) = l.as_object() else {
                lints.push(Lint::new("log_name_invalid", format!("logs[{i}]")));
                continue;
            };
            let raw_name = lo.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let name = raw_name.trim();
            let name_ok = !name.is_empty()
                && !name.contains('\n')
                && !name.contains('\r')
                && !name.contains('\0')
                && name.chars().count() <= 64
                && !logs.iter().any(|x| x.name == name);
            if !name_ok {
                lints.push(Lint::new("log_name_invalid", format!("logs[{i}].name")));
                continue;
            }
            let path = expand_env(lo.get("path").and_then(|v| v.as_str()).unwrap_or("").trim());
            let looks_local = !path.contains(':') || path.chars().nth(1) == Some(':') || is_unc(&path);
            if looks_local && has_parent_dir(Path::new(&path)) {
                lints.push(Lint::new("log_path_invalid", format!("logs[{i}].path")));
                continue;
            }
            if is_unc(&path) {
                lints.push(Lint::new("path_remote", format!("logs[{i}].path")));
            }
            let filter_out = lo
                .get("filter_out")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string()).collect())
                .unwrap_or_default();
            let encoding = lo.get("encoding").and_then(|v| v.as_str()).map(|s| s.trim().to_ascii_lowercase()).filter(|s| s == "utf-8" || s == "cp1251");
            if lo.get("encoding").is_some() && encoding.is_none() {
                lints.push(Lint::new("log_encoding_unknown", format!("logs[{i}].encoding")));
            }
            logs.push(LogSpec { name: name.to_string(), path, filter_out, encoding });
        }
    }

    let tickets = match o.get("tickets") {
        Some(Value::Object(t)) => {
            let rel = |key: &str, default: &str| -> Option<String> {
                let s = t.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()).unwrap_or(default).to_string();
                let p = Path::new(&s);
                if p.is_absolute() || has_parent_dir(p) || is_unc(&s) {
                    None
                } else {
                    Some(s)
                }
            };
            let dir = rel("dir", "tickets");
            let results_dir = rel("results_dir", "results");
            let prompts = rel("prompts", "pc-prompts.json");
            let repo = t.get("repo").and_then(|v| v.as_str()).map(|s| expand_env(s.trim())).filter(|s| !s.is_empty()).map(PathBuf::from);
            let repo_ok = repo.as_ref().map(|p| p.is_absolute() && !has_parent_dir(p)).unwrap_or(false);
            match (dir, results_dir, prompts, repo) {
                (Some(dir), Some(results_dir), Some(prompts), Some(repo)) if repo_ok => Some(TicketsSpec { dir, results_dir, repo, prompts }),
                _ => {
                    lints.push(Lint::new("tickets_invalid", "tickets"));
                    None
                }
            }
        }
        Some(Value::Null) | None => None,
        Some(_) => {
            lints.push(Lint::new("tickets_invalid", "tickets"));
            None
        }
    };

    Ok((Manifest { id, name, type_label, transport, poll_sec, logs, tickets, planned }, lints))
}

/// Фичи манифеста с путями для родовой проверки ядром.
pub fn features(m: &Manifest) -> Vec<FeatureDecl> {
    let mut out = Vec::new();
    if let Some(t) = &m.tickets {
        out.push(FeatureDecl {
            name: "tickets",
            required_paths: vec![t.repo.clone()],
            optional_paths: vec![t.repo.join(&t.dir), t.repo.join(&t.prompts)],
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixtures() -> PathBuf {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../tests/fixtures/manifests"))
    }

    #[test]
    fn id_rules() {
        assert!(is_valid_id("print"));
        assert!(is_valid_id("Print_Studio-2"));
        assert!(!is_valid_id("1abc"));
        assert!(!is_valid_id("печать"));
        assert!(!is_valid_id(""));
        assert!(!is_valid_id(&"a".repeat(65)));
    }

    #[test]
    fn loopback_only() {
        assert_eq!(loopback_base("http://127.0.0.1:8180/print/").unwrap(), "http://127.0.0.1:8180/print");
        assert!(loopback_base("http://localhost:1").is_ok());
        assert!(loopback_base("http://[::1]:8080").is_ok());
        assert!(loopback_base("http://192.168.1.2:80").is_err());
        assert!(loopback_base("https://127.0.0.1").is_err());
        assert!(loopback_base("http://evil@127.0.0.1").is_err());
    }

    #[test]
    fn examples_all_valid() {
        let dir = fixtures().join("examples");
        let mut n = 0;
        for e in std::fs::read_dir(&dir).expect("tests/fixtures/manifests/examples") {
            let p = e.unwrap().path();
            if p.extension().map(|x| x == "json").unwrap_or(false) {
                let text = std::fs::read_to_string(&p).unwrap();
                let (m, lints) = parse(&text).unwrap_or_else(|err| panic!("{}: {err}", p.display()));
                assert!(!m.logs.is_empty(), "{}", p.display());
                assert!(lints.is_empty(), "{}: {lints:?}", p.display());
                n += 1;
            }
        }
        assert_eq!(n, 8);
    }

    #[test]
    fn broken_fixtures() {
        let dir = fixtures().join("broken");
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
        assert!(matches!(parse(&read("bad-id.json")), Err(ManifestParseError::Invalid(_))));
        assert!(matches!(parse(&read("not-loopback.json")), Err(ManifestParseError::Invalid(_))));
        assert!(matches!(parse(&read("unknown-transport.json")), Err(ManifestParseError::Invalid(_))));
        assert!(matches!(parse(&read("dir-parent.json")), Err(ManifestParseError::Invalid(_))));
        assert!(matches!(parse(&read("not-json.json")), Err(ManifestParseError::Json(_))));
        let (m, lints) = parse(&read("local-lints.json")).unwrap();
        let codes: Vec<&str> = lints.iter().map(|l| l.code.as_str()).collect();
        assert_eq!(m.logs.len(), 2, "{:?}", m.logs);
        assert!(codes.contains(&"log_name_invalid"));
        assert!(codes.contains(&"log_path_invalid"));
        assert!(codes.contains(&"path_remote"));
        assert!(codes.contains(&"poll_clamped"));
        assert!(codes.contains(&"tickets_invalid"));
        assert_eq!(m.poll_sec.status, Some(5));
        assert!(m.tickets.is_none());
    }

    #[test]
    fn env_expand_and_features() {
        std::env::set_var("PC_TEST_DIR", "C:\\pc");
        assert_eq!(expand_env("%PC_TEST_DIR%\\x\\%NOPE_VAR%"), "C:\\pc\\x\\%NOPE_VAR%");
        let (m, _) = parse(&std::fs::read_to_string(fixtures().join("examples/infobrain.json")).unwrap()).unwrap();
        let f = features(&m);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].name, "tickets");
        assert_eq!(f[0].required_paths, vec![m.tickets.as_ref().unwrap().repo.clone()]);
    }

    #[test]
    fn planned_module_needs_no_transport() {
        // Модуль «в планах»: объявлен, агента ещё нет — транспорт необязателен.
        let (m, lints) = parse(r#"{"id":"todo1","name":"Задуманный","type":"пока только план","planned":true}"#).unwrap();
        assert!(m.planned);
        assert_eq!(m.transport.kind(), "none");
        assert!(lints.is_empty(), "{lints:?}");

        // Явный kind: none — то же самое.
        let (m2, _) = parse(r#"{"id":"todo2","name":"Ещё один","type":"план","planned":true,"transport":{"kind":"none"}}"#).unwrap();
        assert_eq!(m2.transport.kind(), "none");

        // Без planned транспорт по-прежнему обязателен.
        assert!(matches!(parse(r#"{"id":"todo3","name":"Обычный","type":"x"}"#), Err(ManifestParseError::Invalid(_))));

        // Обычный модуль остаётся не-planned.
        let (m3, _) = parse(r#"{"id":"todo4","name":"Рабочий","type":"x","transport":{"kind":"http","url":"http://127.0.0.1:9000"}}"#).unwrap();
        assert!(!m3.planned);
        assert_eq!(m3.transport.kind(), "http");
    }
}
