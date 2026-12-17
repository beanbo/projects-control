//! Актор модуля (§3.2, §3.3, §3.7, §3.8, §3.9): опрос всех секций, breaker, каналы `link`/`status`,
//! действия и jobs, переменные и метки правок, хвост лога. Единственный писатель состояния модуля.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use secrecy::SecretString;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use pc_contract::model::{Action, Data, Status, Status5, Var};
use pc_contract::{normalize, validate};

use crate::breaker::{Breaker, Transition};
use crate::config::ModuleConfig;
use crate::err::{CmdResult, CoreError};
use crate::ids::ModuleId;
use crate::io::IoLanes;
use crate::notify::{self, BudgetState, Decision, Phase};
use crate::pools::{Lane, Pools};
use crate::ports::{OsPort, ToastRequest};
use crate::store::edits::{EditMark, SharedEdits};
use crate::store::seen::{LastKnown, Link, SharedSeen};
use crate::transport::{self, AgentTransport, Cx, ErrKind};
use crate::view::{
    AttnView, EditView, EncodingView, EventView, JobRef, JobView, LogTailView, PutOutcome, SectionMask, TransportSections,
    TransportStatus, TransportView,
};
use crate::view_store::ViewStore;

const RING_MAX: usize = 300;

/// Пауза перед повторной пробой статуса. Отказы идут пачками по несколько секунд,
/// но держать полосу пула дольше нельзя — одна короткая попытка.
const POLL_RETRY_PAUSE: Duration = Duration::from_millis(800);

pub enum ActorMsg {
    PollNow,
    Tick(Section),
    Reconfigure(ModuleConfig),
    MarkRead { read_ms: u64 },
    Resumed { gap: Duration },
    SetMaintenance { active: bool, grace_sec: u64 },
    ViewChanged { page_open: bool, tab: String, log_file: Option<String> },
    RunAction { action_id: String, confirmed: bool, link_edits: bool, reply: oneshot::Sender<CmdResult<JobRef>> },
    PutVar { name: String, value: String, reply: oneshot::Sender<CmdResult<PutOutcome>> },
    Reveal { name: String, reply: oneshot::Sender<CmdResult<SecretString>> },
    VarCopy { name: String, reply: oneshot::Sender<CmdResult<()>> },
    LogTail { file: String, before: Option<u64>, reply: oneshot::Sender<CmdResult<LogTailView>> },
    DiscardEdits { reply: oneshot::Sender<CmdResult<()>> },
    ApplyRestart { confirmed: bool, reply: oneshot::Sender<CmdResult<JobRef>> },
    ApplyReload { confirmed: bool, reply: oneshot::Sender<CmdResult<JobRef>> },
    Shutdown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkMode {
    None,
    AllPending,
    ReloadOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Status,
    Events,
    Data,
    Log,
    Jobs,
    VarsActions,
}

pub struct ActorDeps {
    pub pools: Arc<Pools>,
    pub io: Arc<IoLanes>,
    pub store: Arc<ViewStore>,
    pub seen: SharedSeen,
    pub edits: SharedEdits,
    pub os: Arc<dyn OsPort>,
    pub sink: Arc<crate::ports::SinkHolder>,
    pub client: reqwest::Client,
    pub last_tick: Arc<AtomicU64>,
}

#[derive(Clone)]
struct Job {
    action_id: String,
    job: String,
    started: Instant,
    state: String, // running | done | failed | timeout | lost
    output: String,
    finished: Option<String>,
    timeout_sec: u32,
    polls: u32,
}

struct OpenLog {
    file: String,
    tail_end: u64,
    size: u64,
}

pub struct ModuleActor {
    id: ModuleId,
    cfg: ModuleConfig,
    transport: Arc<dyn AgentTransport>,
    deps: ActorDeps,
    rx: mpsc::Receiver<ActorMsg>,
    cancel: CancellationToken,
    breaker: Breaker,
    last: LastKnown,
    read_ms: u64,
    agent_status: Option<Status>,
    ring: VecDeque<EventView>,
    vars: Option<Vec<Var>>,
    actions: Option<Vec<Action>>,
    data: Option<Data>,
    jobs: HashMap<String, Job>,
    edits: std::collections::BTreeMap<String, EditMark>,
    open_log: Option<OpenLog>,
    primed: bool,
    last_ok: Option<String>,
    last_status_at: Option<String>,
    last_error: Option<String>,
    latency_ms: Option<u32>,
    tstate: TransportStatus,
    restarts: u32,
    contract_lints: HashMap<String, u32>,
    section_state: HashMap<&'static str, crate::view::SectionState>,
    // уведомления (§3.10)
    phase: Phase,
    budget: BudgetState,
    seen: std::collections::BTreeMap<String, u64>,
    toasted: std::collections::BTreeMap<String, u64>,
    started: Instant,
    // «мигание» статуса (§3.3): гистерезис и окно подтверждённых смен
    gate: crate::flap::StatusGate,
    /// Режим обслуживания (Игровой режим): опрос приостановлен.
    paused: bool,
}

fn now_ms() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}
fn now_rfc3339() -> String {
    pc_contract::time::now_rfc3339()
}
fn mono_ms() -> u64 {
    use std::sync::OnceLock;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

impl ModuleActor {
    pub fn build(id: ModuleId, cfg: ModuleConfig, deps: ActorDeps, cancel: CancellationToken, restarts: u32) -> (ModuleActor, mpsc::Sender<ActorMsg>) {
        let (tx, rx) = mpsc::channel(64);
        let transport = transport::build(&cfg, deps.client.clone());
        let last = deps.seen.last(&id);
        let read_ms = deps.seen.read_ms(&id);
        let edits = deps.edits.marks(&id);
        let (seen, toasted) = deps.seen.seen_state(&id);
        let actor = ModuleActor {
            id,
            cfg,
            transport,
            deps,
            rx,
            cancel,
            phase: Phase::Baseline,
            budget: BudgetState::default(),
            seen,
            toasted,
            started: Instant::now(),
            breaker: Breaker::default(),
            last,
            read_ms,
            agent_status: None,
            ring: VecDeque::new(),
            vars: None,
            actions: None,
            data: None,
            jobs: HashMap::new(),
            edits,
            open_log: None,
            primed: false,
            last_ok: None,
            last_status_at: None,
            last_error: None,
            latency_ms: None,
            tstate: TransportStatus::Ok,
            restarts,
            contract_lints: HashMap::new(),
            section_state: HashMap::new(),
            gate: crate::flap::StatusGate::default(),
            paused: false,
        };
        (actor, tx)
    }

    pub async fn run(mut self) {
        if self.restarts > 0 {
            self.write_status(synthetic_restart());
            self.push_synthetic("pc:actor", pc_contract::model::Kind::Sys, pc_contract::model::Level::Warn, crate::texts::INTERNAL_ERROR);
        }
        // Проставить сохранённые метки в UI сразу.
        if !self.edits.is_empty() {
            self.write_edits();
        }
        // Модуль «в планах»: агента ещё нет, опрашивать нечего. Таймеры опроса
        // выключены целиком, поэтому такой модуль не будит задачу, не занимает пул
        // и не может дать ни обрыва связи, ни уведомления. Актор живёт только ради
        // команд UI, которые для него сводятся к «нечего показывать».
        let planned = self.cfg.manifest.planned;
        let mut t_status = tokio::time::interval(self.cfg.poll.status);
        let mut t_events = tokio::time::interval(self.cfg.poll.events);
        let mut t_data = tokio::time::interval(self.cfg.poll.data);
        let mut t_log = tokio::time::interval(self.cfg.poll.log.max(Duration::from_secs(1)));
        let mut t_jobs = tokio::time::interval(Duration::from_secs(1));
        for t in [&mut t_status, &mut t_events, &mut t_data, &mut t_log, &mut t_jobs] {
            t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        }
        loop {
            self.deps.last_tick.store(mono_ms(), Ordering::SeqCst);
            tokio::select! {
                biased;
                _ = self.cancel.cancelled() => break,
                msg = self.rx.recv() => {
                    match msg {
                        None | Some(ActorMsg::Shutdown) => break,
                        Some(m) => { if self.handle(m, &mut t_status, &mut t_events, &mut t_data).await { break; } }
                    }
                }
                _ = t_status.tick(), if !planned && !self.paused => self.poll_status().await,
                _ = t_events.tick(), if !planned && !self.paused => self.poll_events().await,
                _ = t_data.tick(), if !planned && !self.paused => self.poll_data().await,
                _ = t_log.tick(), if self.open_log.is_some() && !self.paused => self.log_tick().await,
                _ = t_jobs.tick(), if self.has_running_job() => self.jobs_tick().await,
            }
        }
    }

    async fn handle(
        &mut self,
        msg: ActorMsg,
        t_status: &mut tokio::time::Interval,
        t_events: &mut tokio::time::Interval,
        t_data: &mut tokio::time::Interval,
    ) -> bool {
        match msg {
            ActorMsg::Shutdown => return true,
            ActorMsg::PollNow => self.poll_status().await,
            ActorMsg::Tick(_) => {}
            ActorMsg::Reconfigure(cfg) => {
                let poll = cfg.poll;
                self.cfg = cfg;
                // Пересобрать транспорт всегда: подхватывает смену адреса, auth и токена (§3.12).
                self.transport = transport::build(&self.cfg, self.deps.client.clone());
                *t_status = tokio::time::interval(poll.status);
                *t_events = tokio::time::interval(poll.events);
                *t_data = tokio::time::interval(poll.data);
                for t in [t_status, t_events, t_data] {
                    t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                }
            }
            ActorMsg::MarkRead { read_ms } => {
                self.read_ms = read_ms;
                self.write_attn();
            }
            ActorMsg::Resumed { .. } => {
                self.breaker.set_lenient(Instant::now() + Duration::from_secs(10));
                if !self.paused {
                    self.poll_status().await;
                }
            }
            ActorMsg::SetMaintenance { active, grace_sec } => {
                self.paused = active;
                if !active {
                    let grace = Duration::from_secs(grace_sec.max(15));
                    self.breaker.set_lenient(Instant::now() + grace);
                    self.gate = crate::flap::StatusGate::default();
                    if !self.cfg.manifest.planned {
                        self.poll_status().await;
                    }
                }
            }
            ActorMsg::ViewChanged { page_open, tab, log_file } => {
                if page_open && tab == "events" {
                    if let Some(file) = log_file {
                        if self.open_log.as_ref().map(|o| o.file != file).unwrap_or(true) {
                            let _ = self.open_log_tail(&file, None).await;
                        }
                    }
                    self.poll_events().await;
                } else {
                    self.open_log = None;
                }
                if page_open && self.stale_vars() {
                    self.poll_vars_actions().await;
                    self.poll_data().await;
                }
            }
            ActorMsg::RunAction { action_id, confirmed, link_edits, reply } => {
                let mode = if link_edits { LinkMode::AllPending } else { LinkMode::None };
                let r = self.run_action(&action_id, confirmed, mode).await;
                let _ = reply.send(r);
            }
            ActorMsg::ApplyRestart { confirmed, reply } => {
                let r = self.apply_restart(confirmed).await;
                let _ = reply.send(r);
            }
            ActorMsg::ApplyReload { confirmed, reply } => {
                let r = self.apply_reload(confirmed).await;
                let _ = reply.send(r);
            }
            ActorMsg::PutVar { name, value, reply } => {
                let r = self.put_var(&name, &value).await;
                let _ = reply.send(r);
            }
            ActorMsg::Reveal { name, reply } => {
                let r = self.reveal(&name).await;
                let _ = reply.send(r);
            }
            ActorMsg::VarCopy { name, reply } => {
                let _ = reply.send(self.var_copy(&name));
            }
            ActorMsg::LogTail { file, before, reply } => {
                let r = self.open_log_tail(&file, before).await;
                let _ = reply.send(r);
            }
            ActorMsg::DiscardEdits { reply } => {
                let r = self.discard_edits().await;
                let _ = reply.send(r);
            }
        }
        false
    }

    fn lane(&self) -> Lane {
        if self.breaker.is_open() {
            Lane::Slow
        } else {
            Lane::Bg
        }
    }

    fn cx(&self, lane: Lane, timeout_ms: u64) -> Cx {
        Cx::new(Duration::from_millis(timeout_ms), self.cancel.child_token(), lane)
    }

    async fn acquire(&self, lane: Lane) -> Option<tokio::sync::OwnedSemaphorePermit> {
        self.deps.pools.acquire(lane).await
    }

    // ---------- Status ----------
    async fn poll_status(&mut self) {
        // Ручное «Проверить» и реконфигурация тоже зовут опрос — для модуля в планах
        // выходим здесь, чтобы ни один путь не создал ложный обрыв связи.
        if self.cfg.manifest.planned {
            return;
        }
        let Some(permit) = self.acquire(self.lane()).await else { return };
        let mut t0 = Instant::now();
        let mut res = self.transport.status(self.cx(self.lane(), 2500)).await;
        // Одиночный обрыв соединения — не повод считать агента упавшим. Замер 10.09.2026 на
        // машине владельца: 4,5 % отказов на заведомо живом сервере, мгновенный RST или молчание
        // до таймаута, причём рвутся все агенты разом, на разных портах и в разных процессах.
        // Одна повторная попытка убирает почти все ложные обрывы; настоящее зависание тем
        // и отличается, что повтор его не спасает.
        if matches!(&res, Err(e) if matches!(e.kind, ErrKind::Connect | ErrKind::Timeout)) {
            tokio::time::sleep(POLL_RETRY_PAUSE).await;
            t0 = Instant::now();
            res = self.transport.status(self.cx(self.lane(), 2500)).await;
            if res.is_ok() {
                tracing::debug!(module = %self.id, "module.poll_retry_saved");
            }
        }
        drop(permit);
        let latency = t0.elapsed().as_millis() as u32;
        self.last_status_at = Some(now_rfc3339());
        match res {
            Ok(raw) => {
                self.latency_ms = Some(latency);
                self.last_ok.clone_from(&self.last_status_at);
                let norm = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| normalize::status(&raw))) {
                    Ok(n) => n,
                    Err(_) => {
                        self.on_fail(transport::TransportError::new(ErrKind::Decode, "normalize panic"));
                        return;
                    }
                };
                self.count_lints(&norm.lints);
                let tr = self.breaker.on_ok(Instant::now());
                self.tstate = if latency > 2000 { TransportStatus::Slow } else { TransportStatus::Ok };
                self.section_state.insert("status", crate::view::SectionState::Ok);
                self.on_link_transition(tr);
                self.on_status_channel(norm.value.status);
                self.agent_status = Some(norm.value.clone());
                self.write_status(norm.value);
                self.write_transport();
                if !self.primed {
                    self.primed = true;
                    self.poll_vars_actions().await;
                    self.recover_active_jobs().await;
                    self.poll_data().await;
                    self.poll_events().await;
                }
            }
            Err(e) if e.kind == ErrKind::NotFound => {
                self.on_fail(transport::TransportError::new(ErrKind::Decode, "агент не отдаёт /status (HTTP 404)"));
            }
            Err(e) => self.on_fail(e),
        }
    }

    fn on_fail(&mut self, e: transport::TransportError) {
        self.last_error = Some(format!("{:?}", e.kind));
        self.section_state.insert("status", crate::view::SectionState::Err { kind: format!("{:?}", e.kind), text: e.msg.clone() });
        if !e.breaks() {
            self.write_transport();
            return;
        }
        match self.breaker.on_fail(Instant::now()) {
            Transition::JustOpened => {
                tracing::warn!(module = %self.id, kind = ?e.kind, msg = %e.msg, "module.breaker_open");
                self.tstate = TransportStatus::Down;
                self.write_breaker_status();
                self.write_transport();
            }
            Transition::Open => {
                self.tstate = TransportStatus::Down;
                self.write_breaker_status();
                self.write_transport();
            }
            Transition::Counting(n) => {
                tracing::debug!(module = %self.id, fails = n, kind = ?e.kind, "module.poll_failed");
                self.write_transport();
            }
            _ => self.write_transport(),
        }
    }

    fn write_breaker_status(&mut self) {
        if self.last.link != Some(Link::Down) {
            self.on_link_down();
        }
        let mins = self.breaker.last_ok().and_then(|t| t.elapsed().ok()).map(|d| d.as_secs() / 60);
        let mut base = self.agent_status.clone().unwrap_or_else(synthetic_down);
        base.status = Status5::Suspect;
        base.status_text = crate::texts::AGENT_DOWN.to_string();
        base.status_detail = crate::texts::agent_down_detail(mins);
        self.write_status(base);
    }

    // ---------- Events ----------
    async fn poll_events(&mut self) {
        let Some(permit) = self.acquire(self.lane()).await else { return };
        let since = self.ring.iter().filter(|e| e.src != "pc").map(|e| e.ts_ms).max().map(|ms| {
            let dt = chrono::DateTime::from_timestamp_millis(ms - 60_000).unwrap_or_else(chrono::Utc::now);
            dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        });
        let res = self.transport.events(self.cx(self.lane(), 3000), since, 200).await;
        drop(permit);
        let done = match res {
            Ok(raw) => {
                self.section_state.insert("events", crate::view::SectionState::Ok);
                let n = normalize::events(&raw, &now_rfc3339(), now_ms() as i64);
                self.count_lints(&n.lints);
                self.merge_events(n.value);
                true
            }
            Err(e) if e.kind == ErrKind::NotFound || e.kind == ErrKind::Unsupported => {
                self.section_state.insert("events", crate::view::SectionState::Unsupported);
                true
            }
            Err(e) => {
                self.section_state.insert("events", crate::view::SectionState::Err { kind: format!("{:?}", e.kind), text: e.msg });
                false
            }
        };
        // Baseline → Live: первый завершённый опрос событий или таймаут max(60с, 2×poll.events).
        if self.phase == Phase::Baseline && (done || self.started.elapsed() >= self.baseline_timeout()) {
            self.phase = Phase::Live;
        }
    }

    fn baseline_timeout(&self) -> Duration {
        (self.cfg.poll.events * 2).max(Duration::from_secs(60))
    }

    /// Влить агентские события: дедуп по `ts|key`, `decide` (тост/центр), seen/received_ms, кольцо.
    fn merge_events(&mut self, incoming: Vec<pc_contract::model::Event>) {
        let mut added = false;
        // Агент отдаёт новые сверху; чтобы received_ms шли по возрастанию — от старых к новым.
        for e in incoming.into_iter().rev() {
            if self.ingest(e.ts, e.ts_ms, e.level, e.kind, e.src, e.text, e.dedupe, e.ts_approx, false) {
                added = true;
            }
        }
        if added {
            self.ring.make_contiguous().sort_by_key(|a| std::cmp::Reverse(a.ts_ms));
            while self.ring.len() > RING_MAX {
                self.ring.pop_back();
            }
            self.write_events();
        }
    }

    /// Единый путь события (§3.10): ключ, seen, decide, тост, received_ms, кольцо. Возвращает `true`, если добавлено в кольцо.
    #[allow(clippy::too_many_arguments)]
    fn ingest(
        &mut self,
        ts: String,
        ts_ms: i64,
        level: pc_contract::model::Level,
        kind: pc_contract::model::Kind,
        src: String,
        text: String,
        dedupe: Option<String>,
        ts_approx: bool,
        synthetic: bool,
    ) -> bool {
        let key = notify::key_of(dedupe.as_deref(), &text);
        let sk = notify::seen_key(&ts, &key);
        let was_seen = self.seen.contains_key(&sk);
        let received_ms = if was_seen { self.seen[&sk] } else { now_ms() };
        // бюджет: сброс счётчика на новой минуте
        let minute = received_ms / 60_000;
        if self.budget.minute != minute {
            self.budget = BudgetState { minute, count: 0 };
        }
        let decision = notify::decide(notify::PolicyInput {
            source: notify::Source::Event,
            kind,
            level,
            key: &key,
            synthetic,
            seen: was_seen,
            phase: self.phase,
            settings: &self.cfg.toasts,
            now_local: chrono::Local::now().time(),
            toasted_at: self.toasted.get(&key).copied(),
            now_ms: received_ms,
            budget: &self.budget,
        });
        let mut toasted_delta: Option<(&str, u64)> = None;
        if let Decision::Toast { sound } = decision {
            self.budget.count += 1;
            self.emit_toast(&text, ts.clone(), kind, level, sound);
            if !notify::cooldown_window(synthetic, &key).is_zero() {
                self.toasted.insert(key.clone(), received_ms);
                toasted_delta = Some((&key, received_ms));
            }
        }
        // persist seen + toasted
        if !was_seen || toasted_delta.is_some() {
            self.deps.seen.record(&self.id, &sk, received_ms, toasted_delta);
        }
        if was_seen && !synthetic {
            // событие уже видели — в кольцо не дублируем (могло прийти повторно с тем же ts+key)
            if self.ring.iter().any(|e| e.ts == ts && e.dedupe.as_deref() == dedupe.as_deref() && e.text == text) {
                return false;
            }
        }
        self.seen.insert(sk, received_ms);
        self.ring.push_front(EventView { ts, ts_ms, level, kind, src, text, dedupe, repeat: 1, received_ms, ts_approx });
        true
    }

    fn emit_toast(&self, text: &str, ts: String, _kind: pc_contract::model::Kind, _level: pc_contract::model::Level, sound: bool) {
        let title = match &self.agent_status {
            Some(s) => format!("{} — {}", self.cfg.manifest.name, s.status_text.to_lowercase()),
            None => self.cfg.manifest.name.clone(),
        };
        let hm = chrono::DateTime::parse_from_rfc3339(&ts).map(|d| d.format("%H:%M").to_string()).unwrap_or_default();
        let body = if hm.is_empty() { text.to_string() } else { format!("{hm} · {text}") };
        let primary = self.actions.as_ref().and_then(|a| a.iter().find(|x| matches!(x.kind, pc_contract::model::ActionKind::Primary))).map(|a| (a.label.clone(), a.id.clone()));
        self.deps.os.toast(ToastRequest { toast_id: uuid_like(), module_id: self.id.clone(), title, body, primary, sound });
    }

    // ---------- Vars / Actions ----------
    fn stale_vars(&self) -> bool {
        self.vars.is_none() || self.actions.is_none()
    }
    async fn poll_vars_actions(&mut self) {
        if let Some(permit) = self.acquire(self.lane()).await {
            let res = self.transport.vars(self.cx(self.lane(), 3000)).await;
            drop(permit);
            match res {
                Ok(raw) => {
                    self.section_state.insert("vars", crate::view::SectionState::Ok);
                    let n = normalize::vars(&raw);
                    self.count_lints(&n.lints);
                    self.reconcile_edit_orphans(&n.value);
                    self.vars = Some(n.value);
                    self.write_vars();
                }
                Err(e) if e.kind == ErrKind::NotFound => {
                    self.section_state.insert("vars", crate::view::SectionState::Unsupported);
                }
                Err(_) => {}
            }
        }
        if let Some(permit) = self.acquire(self.lane()).await {
            let res = self.transport.actions(self.cx(self.lane(), 3000)).await;
            drop(permit);
            match res {
                Ok(raw) => {
                    self.section_state.insert("actions", crate::view::SectionState::Ok);
                    let n = normalize::actions(&raw);
                    self.count_lints(&n.lints);
                    self.actions = Some(n.value);
                    self.write_actions();
                }
                Err(e) if e.kind == ErrKind::NotFound => {
                    self.section_state.insert("actions", crate::view::SectionState::Unsupported);
                }
                Err(_) => {}
            }
        }
    }

    /// Уборка осиротевших меток: имени больше нет в ответе `/vars` (§3.8).
    fn reconcile_edit_orphans(&mut self, vars: &[Var]) {
        let names: std::collections::HashSet<&str> = vars.iter().map(|v| v.name.as_str()).collect();
        let orphans: Vec<String> = self.edits.keys().filter(|k| !names.contains(k.as_str())).cloned().collect();
        if orphans.is_empty() {
            return;
        }
        for name in orphans {
            self.edits.remove(&name);
            self.deps.edits.remove(&self.id, &name);
            self.count_lints(&[pc_contract::Lint::new("edit_orphan", name)]);
        }
        self.write_edits();
    }

    // ---------- Data ----------
    async fn poll_data(&mut self) {
        let Some(permit) = self.acquire(self.lane()).await else { return };
        let res = self.transport.data(self.cx(self.lane(), 5000)).await;
        drop(permit);
        match res {
            Ok(raw) => {
                self.section_state.insert("data", crate::view::SectionState::Ok);
                let n = normalize::data(&raw);
                self.count_lints(&n.lints);
                self.data = Some(n.value);
                self.write_data();
            }
            Err(e) if e.kind == ErrKind::NotFound => {
                self.section_state.insert("data", crate::view::SectionState::Unsupported);
                self.data = None;
                self.write_data();
            }
            Err(_) => {}
        }
    }

    // ---------- Log ----------
    /// Локальный лог из манифеста: путь задан — хвост читает приложение (контракт §5),
    /// агенту `/log` отдавать не нужно. Возвращаем всё владеющим, чтобы не держать заимствование через await.
    fn local_log(&self, file: &str) -> Option<(std::path::PathBuf, Vec<String>, pc_tail::Encoding)> {
        let l = self.cfg.manifest.logs.iter().find(|l| l.name == file)?;
        if l.path.trim().is_empty() {
            return None;
        }
        let enc = match l.encoding.as_deref() {
            Some("cp1251") => pc_tail::Encoding::Cp1251,
            Some("utf-8") => pc_tail::Encoding::Utf8,
            _ => pc_tail::Encoding::Undecided,
        };
        Some((std::path::PathBuf::from(&l.path), l.filter_out.clone(), enc))
    }

    async fn open_log_tail(&mut self, file: &str, before: Option<u64>) -> CmdResult<LogTailView> {
        let Some(_permit) = self.acquire(Lane::Ui).await else { return Err(CoreError::busy()) };
        if let Some((path, filter_out, encoding)) = self.local_log(file) {
            let t = tokio::task::spawn_blocking(move || {
                pc_tail::read_tail(&pc_tail::TailRequest { path: &path, bytes: pc_tail::TAIL_BYTES, before, filter_out: &filter_out, encoding })
            })
            .await
            .map_err(|_| CoreError::os("чтение лога прервано"))?
            .map_err(|e| CoreError::not_found(format!("лог не прочитан: {e}")))?;
            if before.is_none() {
                self.open_log = Some(OpenLog { file: file.to_string(), tail_end: t.end, size: t.size });
            }
            return Ok(LogTailView {
                file: file.to_string(),
                size: t.size,
                start: t.start,
                end: t.end,
                lines: t.lines,
                encoding: encoding_view(t.encoding_used),
                note: None,
            });
        }
        let raw = self.transport.log_tail(self.cx(Lane::Ui, 5000), file, before).await.map_err(map_err)?;
        let n = normalize::log_tail(&raw);
        let lines = pc_tail::parse_lines(&n.value.text, self.filter_out(file));
        let size = n.value.size;
        let end = n.value.offset + n.value.text.len() as u64;
        let start = n.value.offset;
        if before.is_none() {
            self.open_log = Some(OpenLog { file: file.to_string(), tail_end: end, size });
        }
        Ok(LogTailView {
            file: file.to_string(),
            size,
            start,
            end,
            lines,
            encoding: EncodingView { encoding: "utf-8".into(), locked: true },
            note: None,
        })
    }

    async fn log_tick(&mut self) {
        let Some(open) = self.open_log.as_ref() else { return };
        let file = open.file.clone();
        let from = open.tail_end;
        let Some(_permit) = self.acquire(Lane::Ui).await else { return };
        if let Some((path, filter_out, encoding)) = self.local_log(&file) {
            let read = tokio::task::spawn_blocking(move || {
                pc_tail::read_range(&pc_tail::RangeRequest { path: &path, from, max_bytes: pc_tail::RANGE_BYTES, filter_out: &filter_out, encoding })
            })
            .await;
            let Ok(Ok(t)) = read else { return };
            let rotated = t.size < from;
            if t.end <= from && !rotated {
                return; // новых строк нет
            }
            if let Some(o) = self.open_log.as_mut() {
                o.tail_end = t.end;
                o.size = t.size;
            }
            self.deps.sink.send(crate::view::CoreMessageBody::LogAppend {
                id: self.id.clone(),
                file,
                size: t.size,
                range: [t.start, t.end],
                rotated,
                encoding: encoding_view(t.encoding_used),
                lines: t.lines,
            });
            return;
        }
        // HTTP: агент отдаёт хвост; берём пересечение с tail_end.
        if let Ok(raw) = self.transport.log_tail(self.cx(Lane::Ui, 5000), &file, None).await {
            let n = normalize::log_tail(&raw);
            let lines = pc_tail::parse_lines(&n.value.text, self.filter_out(&file));
            let start = n.value.offset;
            let end = n.value.offset + n.value.text.len() as u64;
            let rotated = n.value.size < from;
            if end <= from && !rotated {
                return; // новых строк нет (mock отдаёт тот же хвост, M11)
            }
            if let Some(o) = self.open_log.as_mut() {
                o.tail_end = end;
                o.size = n.value.size;
            }
            self.deps.sink.send(crate::view::CoreMessageBody::LogAppend {
                id: self.id.clone(),
                file,
                size: n.value.size,
                range: [start, end],
                rotated,
                encoding: EncodingView { encoding: "utf-8".into(), locked: true },
                lines,
            });
        }
    }

    fn filter_out(&self, file: &str) -> &[String] {
        self.cfg.manifest.logs.iter().find(|l| l.name == file).map(|l| l.filter_out.as_slice()).unwrap_or(&[])
    }

    /// Перезахват активных job после перезапуска пульта через опциональный `GET /jobs` (C13).
    /// Также проверяет привязанные к job метки из `edits.json`, если задание успело завершиться в офлайне.
    async fn recover_active_jobs(&mut self) {
        let mut active_ids = std::collections::HashSet::new();
        if let Some(_permit) = self.acquire(Lane::Bg).await {
            if let Ok(raw) = self.transport.jobs(self.cx(Lane::Bg, 4000)).await {
                let norm = normalize::active_jobs(&raw);
                self.count_lints(&norm.lints);
                let mut added = false;
                for aj in norm.value {
                    if aj.state != pc_contract::model::JobState::Running {
                        continue;
                    }
                    active_ids.insert(aj.job.clone());
                    if self.jobs.contains_key(&aj.action) {
                        continue;
                    }
                    let timeout_sec = self
                        .actions
                        .as_ref()
                        .and_then(|list| list.iter().find(|a| a.id == aj.action))
                        .map(|a| a.timeout_sec)
                        .unwrap_or(90);
                    self.jobs.insert(
                        aj.action.clone(),
                        Job {
                            action_id: aj.action,
                            job: aj.job,
                            started: Instant::now(),
                            state: "running".into(),
                            output: String::new(),
                            finished: None,
                            timeout_sec,
                            polls: 0,
                        },
                    );
                    added = true;
                }
                if added {
                    self.write_jobs();
                }
            }
        }
        // Если в edits.json остались метки, привязанные к job из прошлой сессии, и этого job уже нет среди активных —
        // проверим его финальный статус один раз (Done → снять метки; Failed/404 → отвязать job).
        let linked_jobs: Vec<String> = self
            .edits
            .values()
            .filter_map(|m| m.job.clone())
            .filter(|j| !active_ids.contains(j))
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect();
        for job_id in linked_jobs {
            let Some(_permit) = self.acquire(Lane::Bg).await else { break };
            match self.transport.job(self.cx(Lane::Bg, 3000), &job_id).await {
                Ok(raw) => {
                    let n = normalize::job(&raw);
                    match n.value.state {
                        pc_contract::model::JobState::Done => {
                            let cleared = self.deps.edits.clear_linked(&self.id, &job_id);
                            for name in cleared {
                                self.edits.remove(&name);
                            }
                            self.write_edits();
                        }
                        pc_contract::model::JobState::Failed => {
                            self.deps.edits.unlink_job(&self.id, &job_id);
                            for m in self.edits.values_mut() {
                                if m.job.as_deref() == Some(job_id.as_str()) {
                                    m.job = None;
                                }
                            }
                            self.write_edits();
                        }
                        pc_contract::model::JobState::Running => {}
                    }
                }
                Err(e) if e.kind == ErrKind::NotFound => {
                    self.deps.edits.unlink_job(&self.id, &job_id);
                    for m in self.edits.values_mut() {
                        if m.job.as_deref() == Some(job_id.as_str()) {
                            m.job = None;
                        }
                    }
                    self.write_edits();
                }
                Err(_) => {}
            }
        }
    }

    // ---------- Actions / Jobs ----------
    async fn run_action(&mut self, action_id: &str, confirmed: bool, link_mode: LinkMode) -> CmdResult<JobRef> {
        let action = self.actions.as_ref().and_then(|a| a.iter().find(|x| x.id == action_id)).cloned();
        let Some(action) = action else { return Err(CoreError::not_found("действие не найдено")) };
        if matches!(action.kind, pc_contract::model::ActionKind::Primary | pc_contract::model::ActionKind::Danger) && !confirmed {
            return Err(CoreError::invalid("действие требует подтверждения"));
        }
        if let Some(j) = self.jobs.get(action_id) {
            if j.state == "running" {
                return Ok(JobRef { action_id: action_id.into(), job: j.job.clone() });
            }
        }
        let linked = match link_mode {
            LinkMode::None => Vec::new(),
            LinkMode::AllPending => self.pending_marks(false),
            LinkMode::ReloadOnly => self.pending_marks(true),
        };
        let Some(_permit) = self.acquire(Lane::Ui).await else { return Err(CoreError::busy()) };
        let job = self.transport.run_action(self.cx(Lane::Ui, 5000), action_id, action.timeout_sec).await.map_err(map_err)?;
        if !linked.is_empty() {
            self.deps.edits.link_job(&self.id, &linked, &job);
            for n in &linked {
                if let Some(m) = self.edits.get_mut(n) {
                    m.job = Some(job.clone());
                }
            }
            self.write_edits();
        }
        self.jobs.insert(
            action_id.to_string(),
            Job { action_id: action_id.into(), job: job.clone(), started: Instant::now(), state: "running".into(), output: String::new(), finished: None, timeout_sec: action.timeout_sec, polls: 0 },
        );
        self.write_jobs();
        Ok(JobRef { action_id: action_id.into(), job })
    }

    async fn apply_restart(&mut self, confirmed: bool) -> CmdResult<JobRef> {
        if !confirmed {
            return Err(CoreError::invalid("действие требует подтверждения"));
        }
        // primary-действие (первое) — «Перезапустить и применить» со связанными метками (включая reload).
        let primary = self.actions.as_ref().and_then(|a| a.iter().find(|x| matches!(x.kind, pc_contract::model::ActionKind::Primary)).or_else(|| a.first())).map(|a| a.id.clone());
        let Some(id) = primary else { return Err(CoreError::not_found("нет primary-действия")) };
        self.run_action(&id, true, LinkMode::AllPending).await
    }

    /// Применить правки `reload_required`: вызывает действие `reload`, при его отсутствии — фолбэк на primary (`restart`).
    async fn apply_reload(&mut self, confirmed: bool) -> CmdResult<JobRef> {
        if !confirmed {
            return Err(CoreError::invalid("действие требует подтверждения"));
        }
        let reload_id = self.actions.as_ref().and_then(|a| a.iter().find(|x| x.id.eq_ignore_ascii_case("reload")).map(|x| x.id.clone()));
        if let Some(id) = reload_id {
            self.run_action(&id, true, LinkMode::ReloadOnly).await
        } else {
            self.apply_restart(true).await
        }
    }

    fn pending_marks(&self, reload_only: bool) -> Vec<String> {
        self.edits
            .iter()
            .filter(|(_, m)| {
                m.job.is_none()
                    && if reload_only {
                        m.applied == "reload_required"
                    } else {
                        m.applied == "restart_required" || m.applied == "reload_required"
                    }
            })
            .map(|(k, _)| k.clone())
            .collect()
    }

    fn has_running_job(&self) -> bool {
        self.jobs.values().any(|j| j.state == "running")
    }

    async fn jobs_tick(&mut self) {
        let running: Vec<(String, String, Instant, u32)> = self.jobs.values().filter(|j| j.state == "running").map(|j| (j.action_id.clone(), j.job.clone(), j.started, j.timeout_sec)).collect();
        for (action_id, job, started, timeout_sec) in running {
            if started.elapsed() > Duration::from_secs(timeout_sec as u64 + 10) {
                if let Some(j) = self.jobs.get_mut(&action_id) {
                    j.state = "timeout".into();
                    j.finished = Some(now_rfc3339());
                }
                self.deps.edits.unlink_job(&self.id, &job);
                self.write_jobs();
                continue;
            }
            let Some(_permit) = self.acquire(Lane::Ui).await else { continue };
            match self.transport.job(self.cx(Lane::Ui, 3000), &job).await {
                Ok(raw) => {
                    let n = normalize::job(&raw);
                    if let Some(j) = self.jobs.get_mut(&action_id) {
                        j.output = n.value.output.clone();
                        j.polls += 1;
                        match n.value.state {
                            pc_contract::model::JobState::Done => {
                                j.state = "done".into();
                                j.finished = Some(now_rfc3339());
                                let cleared = self.deps.edits.clear_linked(&self.id, &job);
                                for name in cleared {
                                    self.edits.remove(&name);
                                }
                                self.write_edits();
                                self.poll_status().await;
                            }
                            pc_contract::model::JobState::Failed => {
                                j.state = "failed".into();
                                j.finished = Some(now_rfc3339());
                                self.deps.edits.unlink_job(&self.id, &job);
                            }
                            pc_contract::model::JobState::Running => {}
                        }
                    }
                    self.write_jobs();
                }
                Err(e) if e.kind == ErrKind::NotFound => {
                    if let Some(j) = self.jobs.get_mut(&action_id) {
                        j.state = "lost".into();
                        j.finished = Some(now_rfc3339());
                    }
                    self.deps.edits.unlink_job(&self.id, &job);
                    self.write_jobs();
                    self.poll_status().await;
                }
                Err(_) => {}
            }
        }
    }

    // ---------- Vars ----------
    async fn put_var(&mut self, name: &str, value: &str) -> CmdResult<PutOutcome> {
        let var = self.vars.as_ref().and_then(|v| v.iter().find(|x| x.name == name)).cloned();
        let Some(var) = var else { return Err(CoreError::not_found("переменная не найдена")) };
        if !var.writable || !self.transport.caps().put_var {
            return Err(CoreError::unsupported("только чтение"));
        }
        validate::validate(&var.vtype, value).map_err(CoreError::invalid)?;
        let Some(permit) = self.acquire(Lane::Ui).await else { return Err(CoreError::busy()) };
        let raw = self.transport.put_var(self.cx(Lane::Ui, 6000), name, value).await.map_err(map_err)?;
        drop(permit);
        let n = normalize::put_result(&raw);
        let applied = match n.value.applied {
            pc_contract::model::Applied::Live => "live",
            pc_contract::model::Applied::RestartRequired => "restart_required",
            pc_contract::model::Applied::ReloadRequired => "reload_required",
        };
        if applied == "live" {
            // Применение на лету меняет состояние агента сразу — перечитываем секции без ожидания тика.
            self.poll_vars_actions().await;
            self.poll_status().await;
            self.poll_data().await;
        } else {
            let mark = EditMark {
                ts: now_rfc3339(),
                applied: applied.to_string(),
                prev: if var.secret { None } else { var.value.clone() },
                preview: if var.secret { "••••".into() } else { value.to_string() },
                job: None,
            };
            self.deps.edits.set(&self.id, name, mark.clone());
            self.edits.insert(name.to_string(), mark);
            self.write_edits();
        }
        Ok(PutOutcome { applied: applied.to_string() })
    }

    async fn reveal(&mut self, name: &str) -> CmdResult<SecretString> {
        let is_secret = self.vars.as_ref().and_then(|v| v.iter().find(|x| x.name == name)).map(|v| v.secret).unwrap_or(false);
        if !is_secret || !self.transport.caps().reveal {
            return Err(CoreError::unsupported("нельзя показать"));
        }
        let Some(_permit) = self.acquire(Lane::Ui).await else { return Err(CoreError::busy()) };
        let secret = self.transport.reveal(self.cx(Lane::Ui, 5000), name).await.map_err(map_err)?;
        tracing::info!(module = %self.id, name = name, ok = true, "secrets.revealed");
        Ok(secret)
    }

    fn var_copy(&self, name: &str) -> CmdResult<()> {
        let var = self.vars.as_ref().and_then(|v| v.iter().find(|x| x.name == name));
        let Some(var) = var else { return Err(CoreError::not_found("переменная не найдена")) };
        if var.secret {
            return Err(CoreError::invalid("секрет не копируется"));
        }
        let value = var.value.clone().unwrap_or_default();
        self.deps.os.clipboard(&value).map_err(CoreError::os)
    }

    /// Отмена правок (§3.8): для не-секретов с сохранённым `prev` откатываем значение через PUT;
    /// для секретов (`prev == None`) просто снимаем метку. При отказе PUT метка остаётся.
    async fn discard_edits(&mut self) -> CmdResult<()> {
        let items: Vec<(String, Option<String>)> = self.edits.iter().map(|(k, m)| (k.clone(), m.prev.clone())).collect();
        let mut failed: Vec<String> = Vec::new();
        let mut any_put = false;
        for (name, prev) in items {
            if let Some(old_val) = prev {
                if !self.transport.caps().put_var {
                    failed.push(format!("{name}: только чтение"));
                    continue;
                }
                let Some(permit) = self.acquire(Lane::Ui).await else {
                    failed.push(format!("{name}: занято"));
                    continue;
                };
                let res = self.transport.put_var(self.cx(Lane::Ui, 6000), &name, &old_val).await;
                drop(permit);
                match res {
                    Ok(_) => {
                        self.deps.edits.remove(&self.id, &name);
                        self.edits.remove(&name);
                        any_put = true;
                    }
                    Err(e) => {
                        failed.push(format!("{name}: {}", map_err(e).text));
                    }
                }
            } else {
                self.deps.edits.remove(&self.id, &name);
                self.edits.remove(&name);
            }
        }
        self.write_edits();
        if any_put {
            self.poll_vars_actions().await;
            self.poll_status().await;
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(CoreError::new("os", format!("не удалось откатить правки: {}", failed.join("; "))))
        }
    }

    // ---------- каналы / события ----------
    fn on_link_transition(&mut self, tr: Transition) {
        let recovered = matches!(tr, Transition::JustClosed) || (matches!(tr, Transition::Closed) && self.last.link == Some(Link::Down));
        if recovered {
            tracing::info!(module = %self.id, "module.link_up");
            self.push_synthetic("pc:link", pc_contract::model::Kind::Sys, pc_contract::model::Level::Ok, crate::texts::AGENT_UP);
            self.last.link = Some(Link::Up);
            self.last.link_since = Some(now_rfc3339());
            self.persist_last();
        } else if self.last.link.is_none() {
            self.last.link = Some(Link::Up);
            self.persist_last();
        }
    }
    fn on_link_down(&mut self) {
        if self.last.link != Some(Link::Down) {
            // Обрыв в этой сессии → событие с decide (тост).
            tracing::warn!(module = %self.id, "module.link_down");
            self.push_synthetic("pc:link", pc_contract::model::Kind::Err, pc_contract::model::Level::Err, crate::texts::AGENT_DOWN);
            self.last.link = Some(Link::Down);
            self.last.link_since = Some(now_rfc3339());
            self.persist_last();
        } else {
            // Агент лежал и до запуска приложения (last.link == down): строка в ленту без decide (§3.10).
            let since = self.last.link_since.clone().unwrap_or_else(now_rfc3339);
            let received = chrono::DateTime::parse_from_rfc3339(&since).map(|d| d.timestamp_millis().max(0) as u64).unwrap_or_else(|_| now_ms());
            let ts_ms = received as i64;
            let already = self.ring.iter().any(|e| e.dedupe.as_deref() == Some("pc:link") && e.level == pc_contract::model::Level::Err);
            if !already {
                self.ring.push_front(EventView { ts: since, ts_ms, level: pc_contract::model::Level::Err, kind: pc_contract::model::Kind::Err, src: "pc".into(), text: crate::texts::AGENT_DOWN.into(), dedupe: Some("pc:link".into()), repeat: 1, received_ms: received, ts_approx: false });
                self.write_events();
            }
        }
    }
    /// Канал `status` с гистерезисом: смена становится событием только после того, как новое
    /// значение продержалось несколько опросов подряд, а поток смен у мигающего модуля
    /// сворачивается в одну сводку. Плитка при этом показывает текущее чтение как есть —
    /// задержан только рассказ о смене, не сама картина. Правила живут в `crate::flap`.
    fn on_status_channel(&mut self, new: Status5) {
        let Some(prev) = self.last.status else {
            self.last.status = Some(new);
            self.persist_last();
            return;
        };
        let Some(say) = self.gate.observe(prev, new, mono_ms()) else { return };
        self.last.status = Some(say.new);
        self.persist_last();
        tracing::info!(module = %self.id, from = ?prev, to = ?say.new, "module.status");
        if let Some(changes) = say.summary {
            tracing::warn!(module = %self.id, changes, "module.flapping");
            let text = crate::texts::status_flapping(changes);
            self.push_synthetic("pc:flap", pc_contract::model::Kind::Guard, pc_contract::model::Level::Warn, &text);
        }
        // Пока модуль мигает, поштучные события не пишем — в ленте уже висит сводка.
        // Исключение: переход в `err` рассказываем всегда, иначе сводка о мигании
        // спрячет настоящую поломку.
        if say.quiet && say.new != Status5::Err {
            return;
        }
        let (kind, level) = if say.new.rank() < prev.rank() {
            (pc_contract::model::Kind::Guard, if say.new == Status5::Err { pc_contract::model::Level::Err } else { pc_contract::model::Level::Warn })
        } else {
            (pc_contract::model::Kind::Sys, pc_contract::model::Level::Ok)
        };
        self.push_synthetic("pc:status", kind, level, pc_contract::texts::default_status_text(say.new));
    }

    fn persist_last(&self) {
        self.deps.seen.set_last(&self.id, self.last.clone());
    }
    /// Синтетическое событие ядра (pc:link/pc:status/pc:actor) через единый путь `ingest` (с decide/тостом).
    fn push_synthetic(&mut self, dedupe: &str, kind: pc_contract::model::Kind, level: pc_contract::model::Level, text: &str) {
        let ts = now_rfc3339();
        let ts_ms = chrono::Utc::now().timestamp_millis();
        self.ingest(ts, ts_ms, level, kind, "pc".into(), text.into(), Some(dedupe.into()), false, true);
        while self.ring.len() > RING_MAX {
            self.ring.pop_back();
        }
        self.write_events();
    }

    fn count_lints(&mut self, lints: &[pc_contract::Lint]) {
        for l in lints {
            *self.contract_lints.entry(l.code.clone()).or_insert(0) += 1;
        }
    }

    // ---------- запись секций ----------
    fn write_status(&self, s: Status) {
        self.deps.store.update(&self.id, |v| {
            v.status = Some(s);
            SectionMask::STATUS
        });
    }
    fn write_events(&self) {
        let events: Vec<EventView> = self.ring.iter().cloned().collect();
        let attn = self.attn();
        self.deps.store.update(&self.id, |v| {
            v.events = events;
            v.attn = attn;
            SectionMask::EVENTS | SectionMask::ATTN
        });
    }
    fn write_attn(&self) {
        let attn = self.attn();
        self.deps.store.update(&self.id, |v| {
            v.attn = attn;
            SectionMask::ATTN
        });
    }
    fn attn(&self) -> AttnView {
        let unread: Vec<&EventView> = self.ring.iter().filter(|e| e.level != pc_contract::model::Level::Ok && e.received_ms > self.read_ms).collect();
        AttnView { count: unread.len() as u32, err: unread.iter().any(|e| e.level == pc_contract::model::Level::Err), read_ms: self.read_ms }
    }
    fn write_vars(&self) {
        let vars = self.vars.clone();
        self.deps.store.update(&self.id, |v| {
            v.vars = vars;
            SectionMask::VARS
        });
    }
    fn write_actions(&self) {
        let actions = self.actions.clone();
        self.deps.store.update(&self.id, |v| {
            v.actions = actions;
            SectionMask::ACTIONS
        });
    }
    fn write_data(&self) {
        let data = self.data.clone();
        self.deps.store.update(&self.id, |v| {
            v.data = data;
            SectionMask::DATA
        });
    }
    fn write_jobs(&self) {
        let jobs: Vec<JobView> = self.jobs.values().map(|j| JobView { action_id: j.action_id.clone(), job: j.job.clone(), state: j.state.clone(), output: j.output.clone(), started: now_rfc3339_from(j.started) }).collect();
        self.deps.store.update(&self.id, |v| {
            v.jobs = jobs;
            SectionMask::JOBS
        });
    }
    fn write_edits(&self) {
        let edits: Vec<EditView> = self.edits.iter().map(|(name, m)| EditView { name: name.clone(), applied: m.applied.clone(), preview: m.preview.clone(), linked_job: m.job.clone() }).collect();
        self.deps.store.update(&self.id, |v| {
            v.edits = edits;
            SectionMask::EDITS
        });
    }
    fn write_transport(&self) {
        let tv = self.transport_view();
        self.deps.store.update(&self.id, |v| {
            v.transport = tv;
            SectionMask::TRANSPORT
        });
    }
    fn transport_view(&self) -> TransportView {
        let lints = self.contract_lints.iter().map(|(code, count)| pc_contract::LintCount { code: code.clone(), count: *count }).collect();
        let ss = |k: &str| self.section_state.get(k).cloned();
        let sections = TransportSections {
            status: ss("status"),
            events: ss("events"),
            data: ss("data"),
            vars: ss("vars"),
            actions: ss("actions"),
            log: None,
            jobs: None,
        };
        TransportView {
            kind: self.transport.kind().to_string(),
            address: self.transport.describe(),
            state: self.tstate,
            caps: self.transport.caps(),
            sections,
            compat: self.transport.compat(),
            latency_ms: self.latency_ms,
            last_ok: self.last_ok.clone(),
            last_status_at: self.last_status_at.clone(),
            last_error: self.last_error.clone(),
            lints,
            manifest_error: None,
            restarts: self.restarts,
            acl_fixable: false,
        }
    }
}

fn now_rfc3339_from(_i: Instant) -> String {
    now_rfc3339()
}

fn uuid_like() -> String {
    format!("t{}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0))
}

/// Кодировка для UI: пока не встретился не-ASCII байт, решение не закреплено (§3.9).
fn encoding_view(e: pc_tail::Encoding) -> EncodingView {
    match e {
        pc_tail::Encoding::Utf8 => EncodingView { encoding: "utf-8".into(), locked: true },
        pc_tail::Encoding::Cp1251 => EncodingView { encoding: "cp1251".into(), locked: true },
        pc_tail::Encoding::Undecided => EncodingView { encoding: "ascii".into(), locked: false },
    }
}

fn map_err(e: transport::TransportError) -> CoreError {
    match e.kind {
        ErrKind::Busy => CoreError::busy(),
        ErrKind::Unsupported => CoreError::unsupported("не поддержано"),
        ErrKind::NotFound => CoreError::not_found("не найдено"),
        ErrKind::Auth => CoreError::new("auth", "нужен токен"),
        _ => CoreError::new("os", format!("{:?}", e.kind)),
    }
}

fn synthetic_down() -> Status {
    Status {
        status: Status5::Suspect,
        status_text: crate::texts::AGENT_DOWN.to_string(),
        status_detail: String::new(),
        guard: None,
        uptime_sec: None,
        restarts_24h: None,
        last_restart: None,
        restart_hint: String::new(),
        health_24h: None,
        procs: Vec::new(),
    }
}

fn synthetic_restart() -> Status {
    Status {
        status: Status5::Suspect,
        status_text: crate::texts::INTERNAL_ERROR.to_string(),
        status_detail: crate::texts::MODULE_RESTARTED.to_string(),
        guard: None,
        uptime_sec: None,
        restarts_24h: None,
        last_restart: None,
        restart_hint: String::new(),
        health_24h: None,
        procs: Vec::new(),
    }
}
