//! Загрузка и валидация манифестов (§3.2). Пути — из `settings.manifest_paths`; элемент — файл или каталог.
//! Существование путей фич проверяется родовым образом (`FeatureDecl`, SPEC3-3).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pc_contract::manifest::{self, Manifest, ManifestParseError};
use pc_contract::Lint;

use crate::config::{EffectivePoll, ModuleConfig};
use crate::ids::ModuleId;
use crate::store::settings::{PollSettings, ToastSettings};
use crate::view::{AgentRow, Compat, ManifestView, TransportStatus};

#[derive(Clone, Debug)]
pub enum ManifestError {
    Io(String),
    Json(String),
    Invalid(Vec<String>),
    DuplicateId { id: String, first: PathBuf },
    InProgress,
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ManifestError::Io(e) => write!(f, "файл не прочитан: {e}"),
            ManifestError::Json(e) => write!(f, "JSON: {e}"),
            ManifestError::Invalid(v) => write!(f, "{}", v.join("; ")),
            ManifestError::DuplicateId { id, first } => write!(f, "дубль id \"{id}\" с {}", first.display()),
            ManifestError::InProgress => write!(f, "файл записывается"),
        }
    }
}

#[derive(Clone)]
pub struct Loaded {
    pub id: ModuleId,
    pub source: String,
    pub path: PathBuf,
    pub manifest: Arc<Manifest>,
    pub lints: Vec<Lint>,
    /// Имена объявленных фич (валидный блок).
    pub features_declared: Vec<String>,
    /// Имена фич, у которых все `required_paths` существуют.
    pub features: Vec<String>,
    /// lint'ы отсутствующих путей фич.
    pub feature_lints: Vec<Lint>,
}

#[derive(Clone)]
pub struct Failed {
    pub source: String,
    pub path: PathBuf,
    pub error: ManifestError,
}

/// Результат сканирования: успешные (по id, первый побеждает) и ошибочные пути.
pub struct ScanResult {
    pub loaded: Vec<Loaded>,
    pub failed: Vec<Failed>,
}

fn resolve_manifest_path(entry: &str) -> PathBuf {
    let expanded = manifest::expand_env(entry.trim());
    let p = PathBuf::from(&expanded);
    if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("json")) {
        p
    } else {
        p.join("pc-module.json")
    }
}

fn stat_features(m: &Manifest) -> (Vec<String>, Vec<String>, Vec<Lint>) {
    let mut declared = Vec::new();
    let mut present = Vec::new();
    let mut lints = Vec::new();
    for f in manifest::features(m) {
        declared.push(f.name.to_string());
        let mut all = true;
        for p in &f.required_paths {
            if !p.exists() {
                all = false;
                lints.push(Lint::new("feature_path_missing", format!("{}:{}", f.name, p.display())));
            }
        }
        if all {
            present.push(f.name.to_string());
        }
    }
    (declared, present, lints)
}

/// Прочитать и разобрать все пути. Дубли `id` — без учёта регистра, первый по порядку побеждает.
pub fn scan(paths: &[String]) -> ScanResult {
    let mut loaded: Vec<Loaded> = Vec::new();
    let mut failed: Vec<Failed> = Vec::new();
    let mut seen_ids: HashMap<String, PathBuf> = HashMap::new();
    for entry in paths {
        let path = resolve_manifest_path(entry);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                failed.push(Failed { source: entry.clone(), path, error: ManifestError::Io("файл не найден".into()) });
                continue;
            }
            Err(e) => {
                failed.push(Failed { source: entry.clone(), path, error: ManifestError::Io(e.to_string()) });
                continue;
            }
        };
        if text.trim().is_empty() {
            failed.push(Failed { source: entry.clone(), path, error: ManifestError::InProgress });
            continue;
        }
        match manifest::parse(&text) {
            Ok((m, lints)) => {
                let key = m.id.to_lowercase();
                if let Some(first) = seen_ids.get(&key) {
                    failed.push(Failed { source: entry.clone(), path, error: ManifestError::DuplicateId { id: m.id.clone(), first: first.clone() } });
                    continue;
                }
                seen_ids.insert(key, path.clone());
                let (declared, present, feature_lints) = stat_features(&m);
                loaded.push(Loaded {
                    id: ModuleId::new(m.id.clone()),
                    source: entry.clone(),
                    path,
                    manifest: Arc::new(m),
                    lints,
                    features_declared: declared,
                    features: present,
                    feature_lints,
                });
            }
            Err(ManifestParseError::Json(e)) => failed.push(Failed { source: entry.clone(), path, error: ManifestError::Json(e) }),
            Err(ManifestParseError::Invalid(v)) => failed.push(Failed { source: entry.clone(), path, error: ManifestError::Invalid(v) }),
        }
    }
    ScanResult { loaded, failed }
}

pub fn to_config(l: &Loaded, poll: &PollSettings, toasts: ToastSettings, token: Option<secrecy::SecretString>) -> ModuleConfig {
    let auth = l.manifest.transport.auth_token();
    ModuleConfig {
        manifest: l.manifest.clone(),
        path: l.path.clone(),
        lints: l.lints.clone(),
        poll: EffectivePoll::compute(&l.manifest, poll),
        token,
        auth,
        toasts,
    }
}

pub fn manifest_view(cfg: &ModuleConfig) -> ManifestView {
    manifest_view_parts(&cfg.manifest, &cfg.lints, &[], &[])
}

pub fn manifest_view_parts(m: &Manifest, load_lints: &[Lint], feature_lints: &[Lint], features: &[String]) -> ManifestView {
    let logs = m.logs.iter().map(|l| l.name.clone()).collect();
    let declared: Vec<String> = manifest::features(m).into_iter().map(|f| f.name.to_string()).collect();
    let mut lint_counts: HashMap<String, u32> = HashMap::new();
    for l in load_lints.iter().chain(feature_lints.iter()) {
        *lint_counts.entry(l.code.clone()).or_insert(0) += 1;
    }
    let lints = lint_counts.into_iter().map(|(code, count)| pc_contract::LintCount { code, count }).collect();
    let (transport_kind, address) = transport_desc(m);
    ManifestView {
        name: m.name.clone(),
        type_label: m.type_label.clone(),
        logs,
        features: features.to_vec(),
        features_declared: declared,
        transport_kind,
        address,
        lints,
        planned: m.planned,
    }
}

fn transport_desc(m: &Manifest) -> (String, String) {
    match &m.transport {
        manifest::Transport::Http { url, .. } => ("http".into(), url.clone()),
        manifest::Transport::None => ("none".into(), "агента ещё нет".into()),
    }
}

fn resolved_paths(m: &Manifest) -> Vec<String> {
    let mut out: Vec<String> = m.logs.iter().map(|l| l.path.clone()).collect();
    if let Some(t) = &m.tickets {
        out.push(t.repo.display().to_string());
    }
    out
}

/// Строка таблицы агентов для успешно загруженного модуля.
pub fn agent_row_loaded(
    l: &Loaded,
    state: TransportStatus,
    contract_lints: Vec<pc_contract::LintCount>,
    compat: Compat,
    token_set: bool,
) -> AgentRow {
    let (kind, address) = transport_desc(&l.manifest);
    let mut lint_counts: HashMap<String, u32> = HashMap::new();
    for lint in l.lints.iter().chain(l.feature_lints.iter()) {
        *lint_counts.entry(lint.code.clone()).or_insert(0) += 1;
    }
    let mut manifest_lints: Vec<pc_contract::LintCount> = lint_counts.into_iter().map(|(code, count)| pc_contract::LintCount { code, count }).collect();
    manifest_lints.sort_by(|a, b| a.code.cmp(&b.code));
    let mut contract_lints = contract_lints;
    contract_lints.sort_by(|a, b| a.code.cmp(&b.code));
    AgentRow {
        module_id: l.id.clone(),
        source: l.source.clone(),
        duplicate_of: None,
        name: l.manifest.name.clone(),
        kind,
        address,
        resolved: resolved_paths(&l.manifest),
        state,
        manifest_error: None,
        manifest_lints,
        contract_lints,
        compat,
        needs_token: l.manifest.transport.auth_token(),
        token_set,
        acl_fixable: false,
    }
}

/// Строка таблицы агентов для ошибочного пути (актора нет).
pub fn agent_row_failed(f: &Failed, known_id: Option<&String>) -> AgentRow {
    let id = f.path.parent().and_then(|p| p.file_name()).and_then(|s| s.to_str()).unwrap_or("—").to_string();
    AgentRow {
        module_id: ModuleId::new(id.clone()),
        source: f.source.clone(),
        duplicate_of: match &f.error {
            ManifestError::DuplicateId { id, .. } => Some(id.to_ascii_lowercase()),
            _ => known_id.cloned(),
        },
        name: id,
        kind: "—".into(),
        address: f.path.display().to_string(),
        resolved: vec![f.path.display().to_string()],
        state: TransportStatus::Down,
        manifest_error: Some(f.error.to_string()),
        manifest_lints: Vec::new(),
        contract_lints: Vec::new(),
        compat: Compat::Same,
        needs_token: false,
        token_set: false,
        acl_fixable: false,
    }
}

#[allow(dead_code)]
fn _unused(_: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixtures() -> PathBuf {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../tests/fixtures/manifests/examples"))
    }

    #[test]
    fn scans_examples_to_eight() {
        let dir = fixtures();
        let paths: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path().display().to_string())
            .filter(|p| p.ends_with(".json"))
            .collect();
        let res = scan(&paths);
        assert_eq!(res.loaded.len(), 8, "failed: {:?}", res.failed.iter().map(|f| f.error.to_string()).collect::<Vec<_>>());
        assert!(res.failed.is_empty());
        // infobrain объявляет tickets, но каталога репозитория нет → feature_path_missing, фича не активна.
        let ib = res.loaded.iter().find(|l| l.id.as_str() == "infobrain").unwrap();
        assert_eq!(ib.features_declared, vec!["tickets".to_string()]);
        assert!(ib.features.is_empty());
        assert!(ib.feature_lints.iter().any(|l| l.code == "feature_path_missing"));
    }

    #[test]
    fn duplicate_id_case_insensitive() {
        let dir = fixtures();
        let print = dir.join("print.json").display().to_string();
        let res = scan(&[print.clone(), print.clone()]);
        assert_eq!(res.loaded.len(), 1);
        assert!(matches!(res.failed[0].error, ManifestError::DuplicateId { .. }));
    }
}
