//! pc-tickets: фича тикетов (§3.14). Изолирована: от `pc-core` — только `Sink`, `OsPort`, `FeatureHook`, `texts`.
//! Знание ядра о тикетах — пять родовых точек; здесь вся семантика тикетов.

pub mod mantis;
pub mod prompts;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use serde::{Deserialize, Serialize};

use pc_contract::manifest::{Manifest, TicketsSpec};
use pc_core::ids::ModuleId;
use pc_core::ports::{FeatureHook, FocusSpec, OsPort, SinkHolder};
use pc_core::view::CoreMessageBody;

pub use mantis::Ticket;
pub use prompts::{Preset, Prompts};

#[derive(Clone, Debug)]
pub struct TicketsConfig {
    pub repo: PathBuf,
    pub dir: String,
    pub results_dir: String,
    pub prompts: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TicketsSettings {
    #[serde(default)]
    pub claude_shortcut: String,
    #[serde(default = "default_title")]
    pub claude_window_title: String,
    #[serde(default = "default_process")]
    pub claude_process: String,
    #[serde(default)]
    pub claude_cli: String,
}
fn default_title() -> String {
    "Claude".into()
}
fn default_process() -> String {
    "claude.exe".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LocalState {
    #[serde(default = "default_state")]
    pub state: String,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub runs: Vec<RunEntry>,
}
fn default_state() -> String {
    "queued".into()
}
impl Default for LocalState {
    fn default() -> Self {
        LocalState { state: "queued".into(), branch: String::new(), runs: Vec::new() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunEntry {
    pub ts: String,
    pub mode: String, // gui | cli
    pub label: String,
    pub note: String,
    #[serde(default)]
    pub matched_process: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TicketRow {
    pub id: String,
    pub summary: String,
    pub category: String,
    pub status: String,
    pub local: String,
    pub handler: String,
    pub updated: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Link {
    pub kind: String, // branch | result | attachment
    pub label: String,
    pub rel: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachment_index: Option<usize>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TicketFull {
    pub ticket: Ticket,
    pub local: LocalState,
    pub links: Vec<Link>,
    pub cli: Option<CliState>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CliState {
    pub state: String,
    pub output_tail: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct HandoffResult {
    pub focused: bool,
    pub launched: bool,
    pub matched_process: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RunRef {
    pub id: String,
    pub state: String,
}

#[derive(Debug)]
pub enum TicketError {
    NotFound(String),
    Invalid(String),
    Io(String),
}
impl TicketError {
    pub fn code(&self) -> &'static str {
        match self {
            TicketError::NotFound(_) => "not_found",
            TicketError::Invalid(_) => "invalid",
            TicketError::Io(_) => "os",
        }
    }
    pub fn text(&self) -> String {
        match self {
            TicketError::NotFound(s) | TicketError::Invalid(s) | TicketError::Io(s) => s.clone(),
        }
    }
}
pub type TResult<T> = Result<T, TicketError>;

pub enum HtmlSource {
    Path(PathBuf),
    Text(String),
}

struct Run {
    state: String,
    output_tail: String,
    cancel: tokio_util::sync::CancellationToken,
}

type RunsMap = Arc<Mutex<HashMap<(String, String), Run>>>;

pub struct TicketsService {
    modules: RwLock<HashMap<ModuleId, TicketsConfig>>,
    settings: RwLock<TicketsSettings>,
    runs: RunsMap,
    watchers: Mutex<HashMap<ModuleId, tokio_util::sync::CancellationToken>>,
    sink: Arc<SinkHolder>,
    os: Arc<dyn OsPort>,
}

const VALID_LOCAL_STATES: &[&str] = &["queued", "understanding", "plan", "implementing", "review", "delivered"];

fn now() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

impl TicketsService {
    pub fn new(sink: Arc<SinkHolder>, os: Arc<dyn OsPort>, settings: TicketsSettings) -> Arc<TicketsService> {
        Arc::new(TicketsService {
            modules: RwLock::new(HashMap::new()),
            settings: RwLock::new(settings),
            runs: Arc::new(Mutex::new(HashMap::new())),
            watchers: Mutex::new(HashMap::new()),
            sink,
            os,
        })
    }

    pub fn set_settings(&self, s: TicketsSettings) {
        *self.settings.write().unwrap() = s;
    }

    fn cfg(&self, m: &ModuleId) -> TResult<TicketsConfig> {
        self.modules.read().unwrap().get(m).cloned().ok_or_else(|| TicketError::NotFound("модуль без тикетов".into()))
    }

    /// Проверить существование `<repo>` (ленивая проверка, §3.14).
    fn repo(&self, cfg: &TicketsConfig) -> TResult<PathBuf> {
        if cfg.repo.exists() {
            Ok(cfg.repo.clone())
        } else {
            Err(TicketError::NotFound(format!("каталог тикетов не найден: {}", cfg.repo.display())))
        }
    }

    fn tickets_dir(&self, cfg: &TicketsConfig) -> PathBuf {
        cfg.repo.join(&cfg.dir)
    }

    fn feature_changed(&self, m: &ModuleId) {
        self.sink.send(CoreMessageBody::FeatureChanged { feature: "tickets".into(), id: m.clone() });
    }

    pub fn list(&self, m: &ModuleId) -> TResult<Vec<TicketRow>> {
        let cfg = self.cfg(m)?;
        self.repo(&cfg)?;
        let dir = self.tickets_dir(&cfg);
        let mut rows = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if !p.is_dir() {
                    continue;
                }
                let tj = p.join("ticket.json");
                let Ok(t) = read_json::<Ticket>(&tj) else { continue };
                let local = read_json::<LocalState>(&p.join("local.json")).unwrap_or_default();
                rows.push(TicketRow { id: t.id, summary: t.summary, category: t.category, status: t.status, local: local.state, handler: t.handler, updated: t.updated });
            }
        }
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(rows)
    }

    pub fn get(&self, m: &ModuleId, id: &str) -> TResult<TicketFull> {
        let cfg = self.cfg(m)?;
        self.repo(&cfg)?;
        let tdir = self.tickets_dir(&cfg).join(safe_id(id)?);
        let ticket = read_json::<Ticket>(&tdir.join("ticket.json")).map_err(|_| TicketError::NotFound("тикет не найден".into()))?;
        let local = read_json::<LocalState>(&tdir.join("local.json")).unwrap_or_default();
        let links = self.links(&cfg, id, &local, &ticket);
        let cli = self.runs.lock().unwrap().get(&(m.as_str().to_string(), id.to_string())).map(|r| CliState { state: r.state.clone(), output_tail: r.output_tail.clone() });
        Ok(TicketFull { ticket, local, links, cli })
    }

    fn links(&self, cfg: &TicketsConfig, id: &str, local: &LocalState, ticket: &Ticket) -> Vec<Link> {
        let mut out = Vec::new();
        if !local.branch.is_empty() {
            out.push(Link { kind: "branch".into(), label: local.branch.clone(), rel: None, attachment_index: None });
        }
        let results = cfg.repo.join(&cfg.results_dir).join(id);
        if let Ok(rd) = std::fs::read_dir(&results) {
            for e in rd.flatten() {
                if let Some(name) = e.file_name().to_str() {
                    out.push(Link {
                        kind: "result".into(),
                        label: name.to_string(),
                        rel: Some(format!("{}/{}/{}", cfg.results_dir, id, name)),
                        attachment_index: None,
                    });
                }
            }
        }
        for (idx, a) in ticket.attachments.iter().enumerate() {
            let attachment_index = validated_attachment_url(ticket, idx).map(|_| idx);
            out.push(Link { kind: "attachment".into(), label: a.clone(), rel: None, attachment_index });
        }
        out
    }

    pub fn set_local(&self, m: &ModuleId, id: &str, patch: serde_json::Value) -> TResult<()> {
        let cfg = self.cfg(m)?;
        self.repo(&cfg)?;
        if let Some(st) = patch.get("state").and_then(|v| v.as_str()) {
            if !VALID_LOCAL_STATES.contains(&st) {
                return Err(TicketError::Invalid(format!("неизвестный локальный статус: {st}")));
            }
        }
        let tdir = self.tickets_dir(&cfg).join(safe_id(id)?);
        let mut local = read_json::<LocalState>(&tdir.join("local.json")).unwrap_or_default();
        let mut v = serde_json::to_value(&local).unwrap();
        merge(&mut v, &patch);
        local = serde_json::from_value(v).map_err(|e| TicketError::Invalid(e.to_string()))?;
        write_json(&tdir.join("local.json"), &local)?;
        self.feature_changed(m);
        Ok(())
    }

    pub fn prompts(&self, m: &ModuleId) -> TResult<Prompts> {
        let cfg = self.cfg(m)?;
        self.repo(&cfg)?;
        let path = cfg.repo.join(&cfg.prompts);
        read_json::<Prompts>(&path).map_err(|_| TicketError::NotFound("pc-prompts.json не найден".into()))
    }

    pub fn import_html(&self, m: &ModuleId, source: HtmlSource, id_hint: &str) -> TResult<TicketRow> {
        let cfg = self.cfg(m)?;
        self.repo(&cfg)?;
        let html = match source {
            HtmlSource::Text(t) => t,
            HtmlSource::Path(p) => std::fs::read_to_string(&p).map_err(|e| TicketError::Io(e.to_string()))?,
        };
        let t = mantis::parse(&html, id_hint);
        if t.id.trim().is_empty() {
            return Err(TicketError::Invalid("не удалось определить id тикета".into()));
        }
        let tdir = self.tickets_dir(&cfg).join(safe_id(&t.id)?);
        std::fs::create_dir_all(&tdir).map_err(|e| TicketError::Io(e.to_string()))?;
        write_json(&tdir.join("ticket.json"), &t)?;
        if !tdir.join("local.json").exists() {
            write_json(&tdir.join("local.json"), &LocalState::default())?;
        }
        self.feature_changed(m);
        Ok(TicketRow { id: t.id, summary: t.summary, category: t.category, status: t.status, local: "queued".into(), handler: t.handler, updated: t.updated })
    }

    fn build_full_prompt(&self, ticket: &Ticket, preset: Option<&str>, skills: &[String], free: &str, nonce: &str) -> String {
        let task = preset.unwrap_or("").to_string();
        let tt = prompts::TicketText { id: &ticket.id, summary: &ticket.summary, description: &ticket.description, bugnotes: &ticket.bugnotes, attachments: &ticket.attachments };
        prompts::build_prompt(nonce, &task, skills, free, &tt)
    }

    /// Превью промпта (nonce превью ≠ nonce запуска, PRAC3-5).
    pub fn prompt_preview(&self, m: &ModuleId, id: &str, preset: Option<&str>, free: &str) -> TResult<String> {
        let full = self.get(m, id)?;
        let ps = self.prompts(m).unwrap_or_default();
        let (task, skills) = self.preset_task(&ps, preset);
        Ok(self.build_full_prompt(&full.ticket, Some(&task), &skills, free, "preview0"))
    }

    fn preset_task(&self, ps: &Prompts, preset: Option<&str>) -> (String, Vec<String>) {
        let task = preset.and_then(|pid| ps.prompts.iter().find(|p| p.id == pid)).map(|p| p.text.clone()).unwrap_or_default();
        (task, ps.skills.clone())
    }

    /// Режим Claude GUI (§3.14): заголовок+промпт в буфер → поднять окно Claude / ярлык → запись в runs.
    pub fn handoff_gui(&self, m: &ModuleId, id: &str, label: &str, prompt: &str) -> TResult<HandoffResult> {
        let cfg = self.cfg(m)?;
        self.repo(&cfg)?;
        let full = self.get(m, id)?;
        let st = self.settings.read().unwrap().clone();
        let header = prompts::handoff_header(&full.ticket.id, &full.ticket.summary, &cfg.repo.display().to_string(), &cfg.dir, prompt);
        self.os.clipboard(&header).map_err(TicketError::Io)?;
        let spec = FocusSpec { process: st.claude_process.clone(), title_contains: st.claude_window_title.clone() };
        let mut res = self.os.focus_window(spec.clone());
        if !res.focused {
            if st.claude_shortcut.trim().is_empty() {
                self.append_run(m, id, RunEntry { ts: now(), mode: "gui".into(), label: label.into(), note: "окно Claude не найдено; укажите ярлык в настройках".into(), matched_process: None, state: None })?;
                return Err(TicketError::Invalid("укажите ярлык Claude Desktop в Настройках".into()));
            }
            res = self.os.launch_claude(&st.claude_shortcut, spec);
        }
        self.append_run(
            m,
            id,
            RunEntry { ts: now(), mode: "gui".into(), label: label.into(), note: "передано в Claude GUI · результат не отслеживается".into(), matched_process: res.matched_process.clone(), state: None },
        )?;
        Ok(HandoffResult { focused: res.focused, launched: res.launched, matched_process: res.matched_process })
    }

    fn append_run(&self, m: &ModuleId, id: &str, entry: RunEntry) -> TResult<()> {
        let cfg = self.cfg(m)?;
        let tdir = self.tickets_dir(&cfg).join(safe_id(id)?);
        std::fs::create_dir_all(&tdir).map_err(|e| TicketError::Io(e.to_string()))?;
        let mut local = read_json::<LocalState>(&tdir.join("local.json")).unwrap_or_default();
        local.runs.push(entry);
        write_json(&tdir.join("local.json"), &local)?;
        self.feature_changed(m);
        Ok(())
    }

    /// Режим `claude -p` (§3.14): промпт с новым nonce через stdin, `--permission-mode plan|acceptEdits`.
    pub async fn run_cli(&self, m: &ModuleId, id: &str, label: &str, preset: Option<&str>, free: &str, full_access: bool) -> TResult<RunRef> {
        let cfg = self.cfg(m)?;
        self.repo(&cfg)?;
        let full = self.get(m, id)?;
        let ps = self.prompts(m).unwrap_or_default();
        let (task, skills) = self.preset_task(&ps, preset);
        let nonce = prompts::make_nonce();
        let prompt = self.build_full_prompt(&full.ticket, Some(&task), &skills, free, &nonce);

        let st = self.settings.read().unwrap().clone();
        let exe = resolve_claude(&st.claude_cli).ok_or_else(|| TicketError::Invalid("claude CLI не найден: укажите путь в Настройках".into()))?;
        let mode = if full_access { "acceptEdits" } else { "plan" };
        let cancel = tokio_util::sync::CancellationToken::new();
        {
            let mut runs = self.runs.lock().unwrap();
            runs.insert((m.as_str().to_string(), id.to_string()), Run { state: "running".into(), output_tail: String::new(), cancel: cancel.clone() });
        }
        let run_ts = now();
        self.append_run(
            m,
            id,
            RunEntry { ts: run_ts.clone(), mode: "cli".into(), label: label.into(), note: format!("claude -p ({mode})"), matched_process: None, state: Some("running".into()) },
        )?;

        let key = (m.as_str().to_string(), id.to_string());
        let repo = cfg.repo.clone();
        let tdir = self.tickets_dir(&cfg).join(safe_id(id)?);
        let sink = self.sink.clone();
        let mid = m.clone();
        let svc_runs = self.runs.clone();
        let mode = mode.to_string();
        // Spawn: пишет промпт в stdin, параллельно читает stdout+stderr (без дедлока), обновляет local.json.
        tokio::spawn(async move {
            let (state, note) = spawn_claude(&exe, &repo, &mode, &prompt, cancel, &svc_runs, &key).await;
            if let Some(r) = svc_runs.lock().unwrap().get_mut(&key) {
                r.state = state.clone();
            }
            finish_run(&tdir, &run_ts, &state, &note);
            sink.send(CoreMessageBody::FeatureChanged { feature: "tickets".into(), id: mid });
        });
        Ok(RunRef { id: id.into(), state: "running".into() })
    }

    pub fn cancel_cli(&self, m: &ModuleId, id: &str) -> TResult<()> {
        if let Some(r) = self.runs.lock().unwrap().get(&(m.as_str().to_string(), id.to_string())) {
            r.cancel.cancel();
        }
        Ok(())
    }

    /// Открыть путь внутри `<repo>` в Explorer.
    pub fn open_path(&self, m: &ModuleId, rel: &str) -> TResult<()> {
        let cfg = self.cfg(m)?;
        let repo = self.repo(&cfg)?;
        let target = repo.join(rel);
        let canon = target.canonicalize().map_err(|e| TicketError::Io(e.to_string()))?;
        let repo_canon = repo.canonicalize().map_err(|e| TicketError::Io(e.to_string()))?;
        if !canon.starts_with(&repo_canon) {
            return Err(TicketError::Invalid("путь вне репозитория".into()));
        }
        self.os.shell_open(&canon.display().to_string()).map_err(TicketError::Io)
    }

    /// Открыть вложение тикета в браузере (приложение B: строго `http(s)` и хост источника).
    pub fn open_attachment(&self, m: &ModuleId, id: &str, index: usize) -> TResult<()> {
        let full = self.get(m, id)?;
        let url = validated_attachment_url(&full.ticket, index)
            .ok_or_else(|| TicketError::Invalid("ссылка вложения недоступна или не совпадает с хостом источника".into()))?;
        self.os.shell_open(&url).map_err(TicketError::Io)
    }

    fn stop_watcher(&self, id: &ModuleId) {
        if let Some(tok) = self.watchers.lock().unwrap().remove(id) {
            tok.cancel();
        }
    }
}

impl FeatureHook for TicketsService {
    fn feature(&self) -> &'static str {
        "tickets"
    }
    fn on_module_changed(&self, id: &ModuleId, manifest: Option<Arc<Manifest>>) {
        let mut map = self.modules.write().unwrap();
        match manifest.and_then(|m| m.tickets.clone()) {
            Some(TicketsSpec { dir, results_dir, repo, prompts }) => {
                map.insert(id.clone(), TicketsConfig { repo, dir, results_dir, prompts });
            }
            None => {
                map.remove(id);
                drop(map);
                self.stop_watcher(id);
            }
        }
    }
    fn on_view_changed(&self, id: &ModuleId, tab: &str, open: bool) {
        self.stop_watcher(id);
        if !open || tab != "tickets" {
            return;
        }
        let Ok(cfg) = self.cfg(id) else { return };
        let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
        let token = tokio_util::sync::CancellationToken::new();
        self.watchers.lock().unwrap().insert(id.clone(), token.clone());
        let sink = self.sink.clone();
        let mid = id.clone();
        rt.spawn(async move {
            let mut prev = tokio::task::spawn_blocking({
                let c = cfg.clone();
                move || dir_fingerprint(&c)
            })
            .await
            .ok();
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(10));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            tick.tick().await;
            loop {
                tokio::select! {
                    _ = token.cancelled() => break,
                    _ = tick.tick() => {
                        let c = cfg.clone();
                        let next = tokio::task::spawn_blocking(move || dir_fingerprint(&c)).await.ok();
                        if next != prev {
                            prev = next;
                            sink.send(CoreMessageBody::FeatureChanged { feature: "tickets".into(), id: mid.clone() });
                        }
                    }
                }
            }
        });
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, ()> {
    let text = std::fs::read_to_string(path).map_err(|_| ())?;
    serde_json::from_str(&text).map_err(|_| ())
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> TResult<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| TicketError::Io(e.to_string()))?;
    let dir = path.parent().ok_or_else(|| TicketError::Io("нет каталога".into()))?;
    let tmp = dir.join(format!(".{}.tmp", std::process::id()));
    std::fs::write(&tmp, &bytes).map_err(|e| TicketError::Io(e.to_string()))?;
    std::fs::rename(&tmp, path).map_err(|e| TicketError::Io(e.to_string()))?;
    Ok(())
}

fn merge(base: &mut serde_json::Value, patch: &serde_json::Value) {
    match (base, patch) {
        (serde_json::Value::Object(b), serde_json::Value::Object(p)) => {
            for (k, v) in p {
                merge(b.entry(k.clone()).or_insert(serde_json::Value::Null), v);
            }
        }
        (b, p) => *b = p.clone(),
    }
}

/// `id` — только `[A-Za-z0-9_.-]{1,32}` (§3.14, PRAC3-1), защита пути.
fn safe_id(id: &str) -> TResult<String> {
    let ok = !id.is_empty() && id.len() <= 32 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    if ok {
        Ok(id.to_string())
    } else {
        Err(TicketError::Invalid("недопустимый id тикета".into()))
    }
}

fn resolve_claude(cli: &str) -> Option<PathBuf> {
    if !cli.trim().is_empty() {
        let p = PathBuf::from(cli.trim());
        if p.exists() {
            return Some(p);
        }
    }
    // where.exe claude — предпочтение .exe.
    let out = std::process::Command::new("where.exe").arg("claude").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut candidates: Vec<&str> = text.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    candidates.sort_by_key(|c| if c.ends_with(".exe") { 0 } else { 1 });
    candidates.first().map(PathBuf::from)
}

/// Обновить статус и заметку завершённого CLI-запуска в `local.json`.
fn finish_run(tdir: &Path, run_ts: &str, final_state: &str, final_note: &str) {
    let path = tdir.join("local.json");
    let Ok(mut local) = read_json::<LocalState>(&path) else { return };
    if let Some(entry) = local.runs.iter_mut().rev().find(|r| r.mode == "cli" && r.ts == run_ts) {
        entry.state = Some(final_state.to_string());
        if !final_note.is_empty() {
            entry.note = final_note.to_string();
        }
        let _ = write_json(&path, &local);
    }
}

/// Проверка URL вложения: только `http(s)` и точное совпадение хоста с `source_host`.
fn validated_attachment_url(ticket: &Ticket, index: usize) -> Option<String> {
    let expected = ticket.source_host.as_deref()?.to_ascii_lowercase();
    let url = ticket.attachment_urls.get(index)?.as_deref()?;
    let host = mantis::url_host(url)?;
    if host == expected {
        Some(url.to_string())
    } else {
        None
    }
}

/// Лёгкий отпечаток каталогов тикетов, результатов и `pc-prompts.json` для автообновления раз в 10 с.
fn dir_fingerprint(cfg: &TicketsConfig) -> Vec<(String, u64, u128)> {
    let mut out = Vec::new();
    let mut inspect_file = |tag: String, path: &Path| {
        if let Ok(md) = std::fs::metadata(path) {
            let mtime = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis())
                .unwrap_or(0);
            out.push((tag, md.len(), mtime));
        }
    };
    inspect_file("prompts".into(), &cfg.repo.join(&cfg.prompts));
    for (prefix, root) in [("t", cfg.repo.join(&cfg.dir)), ("r", cfg.repo.join(&cfg.results_dir))] {
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if let Ok(sub) = std::fs::read_dir(&p) {
                    for s in sub.flatten() {
                        inspect_file(format!("{prefix}/{name}/{}", s.file_name().to_string_lossy()), &s.path());
                    }
                }
            } else {
                inspect_file(format!("{prefix}/{name}"), &p);
            }
        }
    }
    out.sort();
    out
}

async fn drain_stream<R: tokio::io::AsyncRead + Unpin>(
    mut stream: Option<R>,
    runs: &Arc<Mutex<HashMap<(String, String), Run>>>,
    key: &(String, String),
    prefix: &str,
) {
    use tokio::io::AsyncReadExt;
    let Some(reader) = stream.as_mut() else { return };
    let mut chunk = [0u8; 4096];
    let mut tagged = false;
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let text = String::from_utf8_lossy(&chunk[..n]);
                if let Some(r) = runs.lock().unwrap().get_mut(key) {
                    if !prefix.is_empty() && !tagged {
                        if !r.output_tail.is_empty() && !r.output_tail.ends_with('\n') {
                            r.output_tail.push('\n');
                        }
                        r.output_tail.push_str(prefix);
                        tagged = true;
                    }
                    r.output_tail.push_str(&text);
                    if r.output_tail.len() > 8192 {
                        r.output_tail = tail_str(&r.output_tail, 8192);
                    }
                }
            }
        }
    }
}

async fn spawn_claude(
    exe: &Path,
    repo: &Path,
    mode: &str,
    prompt: &str,
    cancel: tokio_util::sync::CancellationToken,
    runs: &Arc<Mutex<HashMap<(String, String), Run>>>,
    key: &(String, String),
) -> (String, String) {
    let is_cmd = exe.extension().map(|e| e.eq_ignore_ascii_case("cmd")).unwrap_or(false);
    let mut cmd = if is_cmd {
        let mut c = tokio::process::Command::new("cmd.exe");
        c.arg("/d").arg("/c").arg(exe);
        c
    } else {
        tokio::process::Command::new(exe)
    };
    cmd.arg("-p")
        .arg("--permission-mode")
        .arg(mode)
        .arg("--output-format")
        .arg("text")
        .arg("--max-turns")
        .arg("30")
        .current_dir(repo);
    run_child_streaming(cmd, prompt, cancel, runs, key, mode).await
}

/// Запустить дочерний процесс, записать `prompt` в stdin и параллельно вычитать stdout+stderr
/// без риска блокировки на буфере пайпа.
async fn run_child_streaming(
    mut cmd: tokio::process::Command,
    prompt: &str,
    cancel: tokio_util::sync::CancellationToken,
    runs: &Arc<Mutex<HashMap<(String, String), Run>>>,
    key: &(String, String),
    mode: &str,
) -> (String, String) {
    use tokio::io::AsyncWriteExt;
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW (tokio Command)
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return ("failed".into(), format!("ошибка запуска: {e}")),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(prompt.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }
    let out = child.stdout.take();
    let err = child.stderr.take();
    let drain_both = async {
        tokio::join!(
            drain_stream(out, runs, key, ""),
            drain_stream(err, runs, key, "[stderr] "),
        );
    };
    let status = tokio::select! {
        _ = cancel.cancelled() => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return ("killed".into(), format!("claude -p ({mode}) · отменено"));
        }
        _ = drain_both => child.wait().await,
    };
    match status {
        Ok(s) if s.success() => ("done".into(), format!("claude -p ({mode}) · завершено")),
        Ok(s) => {
            let code = s.code().map(|c| format!("код {c}")).unwrap_or_else(|| "ошибка".into());
            ("failed".into(), format!("claude -p ({mode}) · {code}"))
        }
        Err(e) => ("failed".into(), format!("claude -p ({mode}) · {e}")),
    }
}

fn tail_str(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        s.to_string()
    } else {
        s.chars().skip(n - max).collect()
    }
}

#[cfg(test)]
mod acceptance {
    //! Приёмка 6 (спека 3.6): тикет → «В буфер и в Claude» → буфер содержит промпт с id и
    //! неподделываемой границей, окно Claude поднято, запись в `runs`.
    use super::*;
    use pc_core::ports::{FocusResult, SinkHolder};

    #[derive(Default)]
    struct FakeOs {
        clip: Mutex<Vec<String>>,
        focus: Mutex<Vec<String>>,
        opened: Mutex<Vec<String>>,
    }
    impl OsPort for FakeOs {
        fn clipboard(&self, text: &str) -> Result<(), String> {
            self.clip.lock().unwrap().push(text.to_string());
            Ok(())
        }
        fn focus_window(&self, spec: FocusSpec) -> FocusResult {
            self.focus.lock().unwrap().push(spec.process.clone());
            FocusResult { focused: true, launched: false, matched_process: Some("claude.exe".into()) }
        }
        fn shell_open(&self, target: &str) -> Result<(), String> {
            self.opened.lock().unwrap().push(target.to_string());
            Ok(())
        }
    }

    fn manifest_for(repo: &Path) -> Manifest {
        let repo_s = repo.to_string_lossy().replace('\\', "/");
        let j = format!(
            r#"{{"id":"infobrain","name":"INFOBRAIN","type":"стенд","transport":{{"kind":"http","url":"http://127.0.0.1:9931/x"}},
                 "tickets":{{"dir":"tickets","results_dir":"results","repo":"{repo_s}","prompts":"pc-prompts.json"}}}}"#
        );
        let (m, _lints) = pc_contract::manifest::parse(&j).expect("манифест валиден");
        assert!(m.tickets.is_some(), "фича tickets распознана");
        m
    }

    #[test]
    fn acceptance6_handoff_gui_copies_prompt_and_records_run() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path();
        let tdir = repo.join("tickets").join("PC-1");
        std::fs::create_dir_all(&tdir).unwrap();
        std::fs::write(
            tdir.join("ticket.json"),
            r#"{"id":"PC-1","summary":"Ошибка импорта заказов","status":"assigned","handler":"kalen","reporter":"operator","category":"rtserver","priority":"высокий","severity":"крупная","submitted":"2026-09-01","updated":"2026-09-05","description":"Падает при импорте партии.","bugnotes":["первая заметка"],"attachments":[]}"#,
        )
        .unwrap();
        std::fs::write(
            repo.join("pc-prompts.json"),
            r#"{"prompts":[{"id":"goal","label":"▶ Выполнить тикет","result":"results/{id}/","text":"Реши тикет целиком."}],"skills":["/task-understanding","/plan"]}"#,
        )
        .unwrap();

        let os = Arc::new(FakeOs::default());
        let settings: TicketsSettings = serde_json::from_str("{}").unwrap(); // серверные дефолты: claude.exe / Claude
        let svc = TicketsService::new(SinkHolder::new(), os.clone(), settings);
        let mid = ModuleId::new("infobrain");
        svc.on_module_changed(&mid, Some(Arc::new(manifest_for(repo))));

        // Список видит импортированный тикет.
        let rows = svc.list(&mid).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "PC-1");

        // Превью промпта — с границей доверия и данными тикета (nonce превью).
        let preview = svc.prompt_preview(&mid, "PC-1", Some("goal"), "проверь миграции").unwrap();
        assert!(preview.contains("untrusted-ticket-data-preview0"), "в превью есть тег границы");
        assert!(preview.contains("PC-1") && preview.contains("Ошибка импорта заказов"));
        assert!(preview.contains("Реши тикет целиком.") && preview.contains("/task-understanding"));

        // Передача в Claude GUI.
        let res = svc.handoff_gui(&mid, "PC-1", "Выполнить тикет", &preview).unwrap();
        assert!(res.focused, "окно Claude поднято");
        assert_eq!(res.matched_process.as_deref(), Some("claude.exe"));

        // Буфер: заголовок с id и summary + путь к репозиторию + граница доверия.
        let clip = os.clip.lock().unwrap();
        let last = clip.last().expect("что-то скопировано");
        assert!(last.starts_with("Ниже — заголовок и текст тикета"), "канарейка заголовка");
        assert!(last.contains("Тикет PC-1 · Ошибка импорта заказов"));
        assert!(last.contains("/ticket.json"));
        assert!(last.contains("untrusted-ticket-data-"), "граница доверия в буфере");

        // Окно искали по имени процесса из настроек.
        assert_eq!(os.focus.lock().unwrap().as_slice(), &["claude.exe".to_string()]);

        // Запись в runs — «передано в Claude GUI · результат не отслеживается».
        let full = svc.get(&mid, "PC-1").unwrap();
        assert_eq!(full.local.runs.len(), 1);
        let run = &full.local.runs[0];
        assert_eq!(run.mode, "gui");
        assert!(run.note.contains("передано в Claude GUI"));
        assert_eq!(run.state, None);
    }

    #[test]
    fn run_nonce_differs_from_preview() {
        // Границы двух запусков не совпадают (nonce на запуск, PRAC3-5).
        let a = prompts::make_nonce();
        let b = prompts::make_nonce();
        assert_ne!(a, b);
        assert_ne!(a, "preview0");
    }

    #[test]
    fn open_attachment_validates_host_and_scheme() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path();
        let os = Arc::new(FakeOs::default());
        let svc = TicketsService::new(SinkHolder::new(), os.clone(), TicketsSettings::default());
        let mid = ModuleId::new("infobrain");
        svc.on_module_changed(&mid, Some(Arc::new(manifest_for(repo))));

        let html = r#"<html><body><table>
          <tr><td class="category">Summary</td><td>Attachment check</td></tr>
          </table>
          <a href="https://mantis.example.com/file_download.php?file_id=1">good.png</a>
          <a href="https://evil.example.com/file_download.php?file_id=2">foreign.png</a>
          <a href="https://evil@mantis.example.com/file_download.php?file_id=3">spoof.png</a>
          </body></html>"#;
        svc.import_html(&mid, HtmlSource::Text(html.into()), "T-42").unwrap();

        let full = svc.get(&mid, "T-42").unwrap();
        assert_eq!(full.ticket.source_host.as_deref(), Some("mantis.example.com"));
        // Только первый файл проходит проверку хоста и схемы.
        let att_links: Vec<&Link> = full.links.iter().filter(|l| l.kind == "attachment").collect();
        assert_eq!(att_links.len(), 3);
        assert_eq!(att_links[0].attachment_index, Some(0));
        assert_eq!(att_links[1].attachment_index, None);
        assert_eq!(att_links[2].attachment_index, None);

        svc.open_attachment(&mid, "T-42", 0).expect("валидное вложение открывается");
        assert_eq!(os.opened.lock().unwrap().as_slice(), &["https://mantis.example.com/file_download.php?file_id=1".to_string()]);
        assert!(svc.open_attachment(&mid, "T-42", 1).is_err(), "чужой хост отклонён");
        assert!(svc.open_attachment(&mid, "T-42", 2).is_err(), "userinfo-подмена отклонена");
    }

    #[test]
    fn set_local_validates_state_and_persists_branch() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path();
        let tdir = repo.join("tickets").join("T-7");
        std::fs::create_dir_all(&tdir).unwrap();
        std::fs::write(tdir.join("ticket.json"), r#"{"id":"T-7","summary":"Test","status":"new","handler":"","reporter":"","category":"","priority":"","severity":"","submitted":"","updated":"","description":""}"#).unwrap();

        let svc = TicketsService::new(SinkHolder::new(), Arc::new(FakeOs::default()), TicketsSettings::default());
        let mid = ModuleId::new("infobrain");
        svc.on_module_changed(&mid, Some(Arc::new(manifest_for(repo))));

        assert!(svc.set_local(&mid, "T-7", serde_json::json!({ "state": "invalid_stage" })).is_err());
        svc.set_local(&mid, "T-7", serde_json::json!({ "state": "plan", "branch": "fix/t-7" })).unwrap();
        let full = svc.get(&mid, "T-7").unwrap();
        assert_eq!(full.local.state, "plan");
        assert_eq!(full.local.branch, "fix/t-7");
    }

    #[tokio::test]
    async fn streaming_drains_large_stderr_without_deadlock_and_updates_local() {
        let tmp = tempfile::tempdir().unwrap();
        let tdir = tmp.path().join("T-99");
        std::fs::create_dir_all(&tdir).unwrap();
        let ts = "2026-12-16T21:00:00+03:00";
        write_json(
            &tdir.join("local.json"),
            &LocalState {
                state: "queued".into(),
                branch: String::new(),
                runs: vec![RunEntry { ts: ts.into(), mode: "cli".into(), label: "test".into(), note: "running".into(), matched_process: None, state: Some("running".into()) }],
            },
        )
        .unwrap();

        let runs: RunsMap = Arc::new(Mutex::new(HashMap::new()));
        let key = ("m".to_string(), "T-99".to_string());
        let cancel = tokio_util::sync::CancellationToken::new();
        runs.lock().unwrap().insert(key.clone(), Run { state: "running".into(), output_tail: String::new(), cancel: cancel.clone() });

        // Пишем > 32 КБ в stderr и строку в stdout — без чтения stderr буфер пайпа Windows (4 КБ) заблокировался бы.
        let mut cmd = tokio::process::Command::new("powershell.exe");
        cmd.args([
            "-NoProfile",
            "-Command",
            "$chunk = 'E' * 2048; 1..20 | ForEach-Object { [Console]::Error.WriteLine($chunk) }; [Console]::Out.WriteLine('ok-out')",
        ]);
        let (state, note) = tokio::time::timeout(std::time::Duration::from_secs(15), run_child_streaming(cmd, "hi", cancel, &runs, &key, "plan"))
            .await
            .expect("дочерний процесс не должен зависать на буфере stderr");
        assert_eq!(state, "done");
        assert!(note.contains("завершено"));
        let tail = runs.lock().unwrap().get(&key).unwrap().output_tail.clone();
        assert!(tail.chars().count() <= 8192, "хвост ограничен 8192 символами");
        assert!(tail.contains("EEE") || tail.contains("ok-out"));

        finish_run(&tdir, ts, &state, &note);
        let local: LocalState = read_json(&tdir.join("local.json")).unwrap();
        assert_eq!(local.runs[0].state.as_deref(), Some("done"));
        assert!(local.runs[0].note.contains("завершено"));
    }
}
