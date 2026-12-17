//! Оркестратор ядра: один tokio-task с `select!` — команды, супервизия акторов (`JoinSet`),
//! рескан манифестов, flush outbox, сторож живости и пробуждения (§3.2, §3.3, §3.6).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use pc_contract::model::{Status, Status5};

use crate::actor::{ActorDeps, ActorMsg, ModuleActor};
use crate::handle::CoreIn;
use crate::ids::ModuleId;
use crate::io::{ForeignLane, IoLanes};
use crate::manifests::{self, Loaded};
use crate::outbox::Outbox;
use crate::pools::Pools;
use crate::ports::{FeatureHook, OsPort, SinkHolder};
use crate::store::edits::{EditsState, EditsStore, SharedEdits};
use crate::store::seen::{SeenStore, SharedSeen};
use crate::store::settings::Settings;
use crate::store::{RepoConfig, RepoNotice, Repository, StoreThread};
use crate::view::{
    AgentRow, AttnView, Caps, Compat, CoreMessageBody, MaintenanceView, ModuleView, Notice, NoticeLevel, SectionMask, TransportSections,
    TransportStatus, TransportView,
};
use crate::view_store::ViewStore;

const PANIC_WINDOW: Duration = Duration::from_secs(600);

struct ActorEntry {
    tx: mpsc::Sender<ActorMsg>,
    cancel: CancellationToken,
    loaded: Loaded,
    last_tick: Arc<AtomicU64>,
    panics: u32,
    first_panic: Option<Instant>,
    stalled: bool,
    has_token: bool,
}

pub struct Core {
    rx: mpsc::Receiver<CoreIn>,
    store: Arc<ViewStore>,
    pools: Arc<Pools>,
    io: Arc<IoLanes>,
    client: reqwest::Client,
    settings: Arc<Repository<Settings>>,
    seen: SharedSeen,
    edits: SharedEdits,
    os: Arc<dyn OsPort>,
    sink: Arc<SinkHolder>,
    hooks: Vec<Arc<dyn FeatureHook>>,
    outbox: Outbox,
    actors: HashMap<ModuleId, ActorEntry>,
    /// Остановленные после 3 паник — ждут `manifests_rescan()` (§3.2).
    stopped: HashMap<ModuleId, Loaded>,
    set: JoinSet<ModuleId>,
    task_ids: HashMap<tokio::task::Id, ModuleId>,
    failed: Vec<manifests::Failed>,
    missing_since: HashMap<ModuleId, Instant>,
    notices: Vec<Notice>,
    hidden: bool,
    pending_intent: Option<crate::view::PendingIntent>,
    intent_token: u64,
    last_wall: SystemTime,
    last_mono: Instant,
    check_budget: crate::notify::BudgetState,
    maintenance: bool,
    maintenance_until: Option<Instant>,
    maintenance_until_ms: Option<u64>,
    active_view: Option<(ModuleId, String, Option<String>)>,
}

fn mono_ms() -> u64 {
    use std::sync::OnceLock;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

impl Core {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        rx: mpsc::Receiver<CoreIn>,
        store: Arc<ViewStore>,
        pools: Arc<Pools>,
        io: Arc<IoLanes>,
        client: reqwest::Client,
        settings: Arc<Repository<Settings>>,
        seen: SharedSeen,
        edits: SharedEdits,
        os: Arc<dyn OsPort>,
        sink: Arc<SinkHolder>,
        hooks: Vec<Arc<dyn FeatureHook>>,
        notices: Vec<Notice>,
    ) -> Core {
        Core {
            rx,
            store,
            pools,
            io,
            client,
            settings,
            seen,
            edits,
            os: os.clone(),
            sink: sink.clone(),
            hooks,
            outbox: Outbox::new(os, sink),
            actors: HashMap::new(),
            stopped: HashMap::new(),
            set: JoinSet::new(),
            task_ids: HashMap::new(),
            failed: Vec::new(),
            missing_since: HashMap::new(),
            notices,
            hidden: false,
            pending_intent: None,
            intent_token: 0,
            last_wall: SystemTime::now(),
            last_mono: Instant::now(),
            check_budget: Default::default(),
            maintenance: false,
            maintenance_until: None,
            maintenance_until_ms: None,
            active_view: None,
        }
    }

    pub async fn run(mut self) {
        self.rescan(false).await;
        let mut flush = tokio::time::interval(Duration::from_millis(100));
        flush.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut slow = tokio::time::interval(Duration::from_secs(10));
        slow.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut rescan = tokio::time::interval(Duration::from_secs(60));
        rescan.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        rescan.reset();
        loop {
            tokio::select! {
                msg = self.rx.recv() => {
                    match msg {
                        None => break,
                        Some(CoreIn::Shutdown { reply }) => {
                            self.shutdown().await;
                            let _ = reply.send(());
                            break;
                        }
                        Some(m) => self.handle(m).await,
                    }
                }
                _ = flush.tick() => self.outbox.flush(&self.store),
                _ = slow.tick() => self.tick_slow(),
                _ = rescan.tick() => {
                    if self.settings.reload_if_changed().unwrap_or(false) {
                        self.reconfigure_all();
                        self.push_notice("settings_reloaded", NoticeLevel::Info, "настройки изменены извне, перечитано");
                    }
                    self.rescan(false).await;
                }
                joined = self.set.join_next_with_id(), if !self.set.is_empty() => {
                    if let Some(res) = joined {
                        self.on_actor_finished(res);
                    }
                }
            }
        }
    }

    async fn set_hidden(&mut self, h: bool) {
        if self.hidden == h {
            return;
        }
        self.hidden = h;
        self.outbox.send(CoreMessageBody::VisibilityChanged { hidden: h });
        // При скрытии в трей останавливаем фоновый опрос лога и фич; при возврате окна восстанавливаем.
        if let Some((id, tab, log_file)) = self.active_view.clone() {
            if let Some(e) = self.actors.get(&id) {
                let msg = if h {
                    ActorMsg::ViewChanged { page_open: false, tab: String::new(), log_file: None }
                } else {
                    ActorMsg::ViewChanged { page_open: true, tab: tab.clone(), log_file }
                };
                let _ = e.tx.send(msg).await;
            }
            for hook in &self.hooks {
                hook.on_view_changed(&id, &tab, !h);
            }
        }
    }

    async fn apply_view_changed(&mut self, module_id: Option<ModuleId>, tab: Option<String>, log_file: Option<String>) {
        let next_tab = tab.unwrap_or_default();
        if let Some((prev_id, prev_tab, _)) = self.active_view.clone() {
            let switching_module = module_id.as_ref() != Some(&prev_id);
            let switching_tab = !switching_module && prev_tab != next_tab;
            if switching_module {
                if let Some(e) = self.actors.get(&prev_id) {
                    let _ = e.tx.send(ActorMsg::ViewChanged { page_open: false, tab: String::new(), log_file: None }).await;
                }
                for h in &self.hooks {
                    h.on_view_changed(&prev_id, &prev_tab, false);
                }
            } else if switching_tab {
                for h in &self.hooks {
                    h.on_view_changed(&prev_id, &prev_tab, false);
                }
            }
        }
        if let Some(id) = module_id {
            self.active_view = Some((id.clone(), next_tab.clone(), log_file.clone()));
            if !self.hidden {
                if let Some(e) = self.actors.get(&id) {
                    let _ = e.tx.send(ActorMsg::ViewChanged { page_open: true, tab: next_tab.clone(), log_file }).await;
                }
                for h in &self.hooks {
                    h.on_view_changed(&id, &next_tab, true);
                }
            }
        } else {
            self.active_view = None;
        }
    }

    fn maintenance_view(&self) -> MaintenanceView {
        if self.maintenance {
            MaintenanceView { active: true, until_ms: None }
        } else if self.maintenance_until.is_some_and(|u| Instant::now() < u) {
            MaintenanceView { active: false, until_ms: self.maintenance_until_ms }
        } else {
            MaintenanceView::default()
        }
    }

    async fn handle(&mut self, msg: CoreIn) {
        match msg {
            CoreIn::Subscribe { sink, reply } => {
                self.outbox.set_sink(sink);
                self.send_snapshot();
                let _ = reply.send(());
            }
            CoreIn::UiReady { first_paint_ms } => tracing::info!(first_paint_ms, "ui.ready"),
            CoreIn::ViewChanged { module_id, tab, log_file } => {
                self.apply_view_changed(module_id, tab, log_file).await;
            }
            CoreIn::RunAction { module_id, action_id, confirmed, reply } => {
                self.forward(&module_id, reply, |r| ActorMsg::RunAction { action_id, confirmed, link_edits: false, reply: r }).await;
            }
            CoreIn::ApplyRestart { module_id, confirmed, reply } => {
                self.forward(&module_id, reply, |r| ActorMsg::ApplyRestart { confirmed, reply: r }).await;
            }
            CoreIn::ApplyReload { module_id, confirmed, reply } => {
                self.forward(&module_id, reply, |r| ActorMsg::ApplyReload { confirmed, reply: r }).await;
            }
            CoreIn::PutVar { module_id, name, value, reply } => {
                self.forward(&module_id, reply, |r| ActorMsg::PutVar { name, value, reply: r }).await;
            }
            CoreIn::Reveal { module_id, name, reply } => {
                self.forward(&module_id, reply, |r| ActorMsg::Reveal { name, reply: r }).await;
            }
            CoreIn::VarCopy { module_id, name, reply } => {
                self.forward(&module_id, reply, |r| ActorMsg::VarCopy { name, reply: r }).await;
            }
            CoreIn::LogTail { module_id, file, before, reply } => {
                self.forward(&module_id, reply, |r| ActorMsg::LogTail { file, before, reply: r }).await;
            }
            CoreIn::LogPath { module_id, file, reply } => {
                let r = self.resolve_local_log_path(&module_id, &file);
                let _ = reply.send(r);
            }
            CoreIn::EditsDiscard { module_id, reply } => {
                self.forward(&module_id, reply, |r| ActorMsg::DiscardEdits { reply: r }).await;
            }
            CoreIn::SettingsUpdate { patch, base, reply } => {
                let r = self.settings_update(patch, base).await;
                let _ = reply.send(r);
            }
            CoreIn::AgentTokenSet { module_id, token, reply } => {
                let r = self.agent_token_set(&module_id, &token).await;
                let _ = reply.send(r);
            }
            CoreIn::AgentTokenDelete { module_id, reply } => {
                let r = self.agent_token_delete(&module_id).await;
                let _ = reply.send(r);
            }
            CoreIn::ToastActivated { intent } => {
                self.intent_token += 1;
                let token = self.intent_token;
                let expires_at = chrono::Utc::now().checked_add_signed(chrono::Duration::seconds(30)).unwrap_or_else(chrono::Utc::now).to_rfc3339();
                let pending = crate::view::PendingIntent { token, intent, expires_at };
                self.pending_intent = Some(pending.clone());
                // Окно показывает ОС-адаптер, а признак видимости ядро ставит само: адаптер не может
                // синхронно обратиться к ядру, мы внутри его задачи.
                self.os.show_window();
                self.set_hidden(false).await;
                self.outbox.send(CoreMessageBody::UiIntent { pending });
            }
            CoreIn::UiIntentAck { token } => {
                if self.pending_intent.as_ref().map(|p| p.token == token).unwrap_or(false) {
                    self.pending_intent = None;
                }
            }
            CoreIn::MarkRead { ids, reply } => {
                let targets: Vec<ModuleId> = ids.unwrap_or_else(|| self.actors.keys().cloned().collect());
                let now = wall_ms();
                self.seen.mark_read(&targets, now);
                for id in &targets {
                    if let Some(e) = self.actors.get(id) {
                        let _ = e.tx.send(ActorMsg::MarkRead { read_ms: now }).await;
                    }
                }
                let _ = reply.send(());
            }
            CoreIn::RescanManifests { reply } => {
                self.rescan(true).await;
                let _ = reply.send(());
            }
            CoreIn::ModuleRefresh { module_id } => {
                if let Some(e) = self.actors.get(&module_id) {
                    let _ = e.tx.send(ActorMsg::PollNow).await;
                }
            }
            CoreIn::RefreshAll { reply } => {
                for e in self.actors.values() {
                    let _ = e.tx.send(ActorMsg::PollNow).await;
                }
                let _ = reply.send(());
            }
            CoreIn::SetHidden(h) => self.set_hidden(h).await,
            CoreIn::SetMaintenance { active, grace_sec } => {
                self.maintenance = active;
                if active {
                    self.maintenance_until = None;
                    self.maintenance_until_ms = None;
                } else if grace_sec > 0 {
                    self.maintenance_until = Some(Instant::now() + Duration::from_secs(grace_sec));
                    self.maintenance_until_ms = Some(wall_ms().saturating_add(grace_sec.saturating_mul(1000)));
                } else {
                    self.maintenance_until = None;
                    self.maintenance_until_ms = None;
                }
                tracing::info!(active, grace_sec, "core.maintenance");
                self.outbox.send(CoreMessageBody::MaintenanceChanged { maintenance: self.maintenance_view() });
                for e in self.actors.values() {
                    let _ = e.tx.send(ActorMsg::SetMaintenance { active, grace_sec }).await;
                }
            }
            CoreIn::Shutdown { reply } => {
                self.shutdown().await;
                let _ = reply.send(());
            }
        }
    }

    /// Переслать интерактивную команду актору; если модуля нет — ответить `not_found`.
    async fn forward<T: Send + 'static>(
        &self,
        id: &ModuleId,
        reply: tokio::sync::oneshot::Sender<crate::err::CmdResult<T>>,
        make: impl FnOnce(tokio::sync::oneshot::Sender<crate::err::CmdResult<T>>) -> ActorMsg,
    ) {
        match self.actors.get(id) {
            Some(e) => {
                let _ = e.tx.send(make(reply)).await;
            }
            None => {
                let _ = reply.send(Err(crate::err::CoreError::not_found("модуль не найден")));
            }
        }
    }

    fn deps(&self, last_tick: Arc<AtomicU64>) -> ActorDeps {
        ActorDeps {
            pools: self.pools.clone(),
            io: self.io.clone(),
            store: self.store.clone(),
            seen: self.seen.clone(),
            edits: self.edits.clone(),
            os: self.os.clone(),
            sink: self.sink.clone(),
            client: self.client.clone(),
            last_tick,
        }
    }

    fn read_token(&self, loaded: &Loaded) -> Option<secrecy::SecretString> {
        if !loaded.manifest.transport.auth_token() {
            return None;
        }
        crate::secrets::get_token(loaded.id.as_str()).ok()
    }

    fn spawn_actor(&mut self, loaded: Loaded, restarts: u32) {
        let poll = self.settings.with(|s| s.poll);
        let toasts = self.settings.with(|s| s.toasts.clone());
        let token = self.read_token(&loaded);
        let has_token = token.is_some();
        let cfg = manifests::to_config(&loaded, &poll, toasts, token);
        let cancel = CancellationToken::new();
        let last_tick = Arc::new(AtomicU64::new(mono_ms()));
        let (actor, tx) = ModuleActor::build(loaded.id.clone(), cfg, self.deps(last_tick.clone()), cancel.clone(), restarts);
        if self.maintenance {
            let _ = tx.try_send(ActorMsg::SetMaintenance { active: true, grace_sec: 0 });
        }
        let id = loaded.id.clone();
        let ah = self.set.spawn(async move {
            actor.run().await;
            id
        });
        self.task_ids.insert(ah.id(), loaded.id.clone());
        self.actors.insert(
            loaded.id.clone(),
            ActorEntry { tx, cancel, loaded, last_tick, panics: restarts, first_panic: None, stalled: false, has_token },
        );
    }

    async fn rescan(&mut self, revive_stopped: bool) {
        if revive_stopped {
            let revive: Vec<Loaded> = self.stopped.drain().map(|(_, l)| l).collect();
            for l in revive {
                self.store.set_override(&l.id, None);
                self.spawn_actor(l, 0);
            }
        }
        let paths = self.settings.with(|s| s.manifest_paths.clone());
        let configured: HashSet<String> = paths.iter().cloned().collect();
        let scan = self.io.run(ForeignLane::Cfg, move || manifests::scan(&paths)).await;
        let seen = self.seen.repo();
        let old_ids = seen.with(|s| s.manifest_ids.clone());
        let mut known_ids = old_ids.clone();
        known_ids.retain(|path, _| configured.contains(path));
        for l in &scan.loaded {
            known_ids.insert(l.source.clone(), l.id.as_str().to_ascii_lowercase());
        }
        for f in &scan.failed {
            if let manifests::ManifestError::DuplicateId { id, .. } = &f.error {
                known_ids.insert(f.source.clone(), id.to_ascii_lowercase());
            }
        }
        if old_ids != known_ids {
            seen.update(|s| s.manifest_ids = known_ids);
            let _ = seen.flush();
        }
        self.failed = scan.failed;
        let new_ids: HashSet<ModuleId> = scan.loaded.iter().map(|l| l.id.clone()).collect();

        for l in &scan.loaded {
            self.missing_since.remove(&l.id);
            if self.stopped.contains_key(&l.id) {
                continue; // остановлен после паник — ждёт ручного рескана
            }
            match self.actors.get_mut(&l.id) {
                None => {
                    self.insert_initial_view(l);
                    self.spawn_actor(l.clone(), 0);
                    for h in &self.hooks {
                        h.on_module_changed(&l.id, Some(l.manifest.clone()));
                    }
                    if let Some(module) = self.store.snapshot().into_iter().find(|v| v.id == l.id) {
                        self.outbox.add_module(module);
                    }
                }
                Some(entry) => {
                    let manifest_changed = entry.loaded.manifest != l.manifest || entry.loaded.path != l.path;
                    let view_changed = entry.loaded.features != l.features || entry.loaded.lints.len() != l.lints.len();
                    entry.loaded.source.clone_from(&l.source);
                    if manifest_changed || view_changed {
                        entry.loaded = l.clone();
                        let tx = entry.tx.clone();
                        self.update_manifest_view(l);
                        for h in &self.hooks {
                            h.on_module_changed(&l.id, Some(l.manifest.clone()));
                        }
                        if manifest_changed {
                            let poll = self.settings.with(|s| s.poll);
                            let toasts = self.settings.with(|s| s.toasts.clone());
                            let token = self.read_token(l);
                            let cfg = manifests::to_config(l, &poll, toasts, token);
                            let _ = tx.send(ActorMsg::Reconfigure(cfg)).await;
                        }
                    }
                }
            }
        }

        let existing: Vec<_> = self.actors.values().map(|a| &a.loaded).chain(self.stopped.values())
            .map(|loaded| (loaded.id.clone(), configured.contains(&loaded.source)))
            .collect();
        for (id, still_configured) in existing {
            if new_ids.contains(&id) {
                continue;
            }
            let since = *self.missing_since.entry(id.clone()).or_insert_with(Instant::now);
            // §3.2: ожидание защищает от временной ошибки чтения. Изменённый оператором
            // список путей можно применить сразу.
            if !still_configured || since.elapsed() >= Duration::from_secs(120) {
                self.stop_actor(&id).await;
                self.store.remove(&id);
                self.missing_since.remove(&id);
                self.stopped.remove(&id);
                for h in &self.hooks {
                    h.on_module_changed(&id, None);
                }
                self.outbox.remove_module(&id);
            }
        }

        if !self.actors.is_empty() {
            let active: HashSet<String> = self.actors.keys().chain(self.stopped.keys()).map(|id| id.as_str().to_string()).collect();
            self.seen.prune_removed(&active, wall_ms());
        }

        if self.outbox.has_sink() {
            let agents = self.agents();
            self.outbox.send(CoreMessageBody::AgentsChanged { agents });
        }
    }

    fn insert_initial_view(&self, l: &Loaded) {
        let view = initial_view(l, self.seen.read_ms(&l.id));
        self.store.insert(l.id.clone(), view);
    }

    fn update_manifest_view(&self, l: &Loaded) {
        let mv = manifests::manifest_view_parts(&l.manifest, &l.lints, &l.feature_lints, &l.features);
        self.store.update(&l.id, |v| {
            v.manifest = mv;
            SectionMask::MANIFEST
        });
    }

    async fn stop_actor(&mut self, id: &ModuleId) {
        if let Some((active_id, active_tab, _)) = self.active_view.clone() {
            if &active_id == id {
                self.active_view = None;
                for h in &self.hooks {
                    h.on_view_changed(&active_id, &active_tab, false);
                }
            }
        }
        if let Some(entry) = self.actors.remove(id) {
            entry.cancel.cancel();
            let _ = entry.tx.send(ActorMsg::Shutdown).await;
        }
    }

    fn on_actor_finished(&mut self, joined: Result<(tokio::task::Id, ModuleId), tokio::task::JoinError>) {
        match joined {
            Ok((tid, _id)) => {
                self.task_ids.remove(&tid);
            }
            Err(join_err) => {
                let tid = join_err.id();
                let Some(id) = self.task_ids.remove(&tid) else { return };
                if !join_err.is_panic() {
                    return;
                }
                let Some(entry) = self.actors.remove(&id) else { return };
                tracing::warn!(module = %id, "actor.panic");
                let now = Instant::now();
                let (panics, first) = match entry.first_panic {
                    Some(t) if now.duration_since(t) < PANIC_WINDOW => (entry.panics + 1, Some(t)),
                    _ => (1, Some(now)),
                };
                if panics >= 3 {
                    self.store.set_override(&id, Some(stopped_status()));
                    self.stopped.insert(id.clone(), entry.loaded);
                } else {
                    let loaded = entry.loaded.clone();
                    self.spawn_actor(loaded, panics);
                    if let Some(e) = self.actors.get_mut(&id) {
                        e.panics = panics;
                        e.first_panic = first;
                    }
                    self.push_notice("actor_restarted", NoticeLevel::Warn, "модуль перезапущен после внутренней ошибки");
                }
            }
        }
    }

    fn tick_slow(&mut self) {
        let now_wall = SystemTime::now();
        let now_mono = Instant::now();
        let wall_gap = now_wall.duration_since(self.last_wall).unwrap_or_default();
        let mono_gap = now_mono.duration_since(self.last_mono);
        let resumed = wall_gap.saturating_sub(mono_gap) > Duration::from_secs(60) || mono_gap > Duration::from_secs(70);
        if resumed {
            for e in self.actors.values() {
                let _ = e.tx.try_send(ActorMsg::Resumed { gap: wall_gap });
            }
        }
        self.last_wall = now_wall;
        self.last_mono = now_mono;

        self.seen.flush_debounced();
        if self.maintenance {
            return;
        }
        let now = mono_ms();
        let ids: Vec<ModuleId> = self.actors.keys().cloned().collect();
        for id in ids {
            let (stalled_now, was_stalled) = {
                let e = &self.actors[&id];
                let limit = (e.loaded.manifest.poll_sec.status.unwrap_or(30) as u64 * 3 * 1000).max(90_000);
                (now.saturating_sub(e.last_tick.load(Ordering::SeqCst)) > limit, e.stalled)
            };
            if stalled_now && !was_stalled {
                self.store.set_override(&id, Some(stalled_status()));
                if let Some(e) = self.actors.get_mut(&id) {
                    e.stalled = true;
                }
            } else if !stalled_now && was_stalled {
                self.store.set_override(&id, None);
                if let Some(e) = self.actors.get_mut(&id) {
                    e.stalled = false;
                }
            }
        }
        let in_grace = match self.maintenance_until {
            Some(u) if Instant::now() < u => true,
            Some(_) => {
                self.maintenance_until = None;
                self.maintenance_until_ms = None;
                self.outbox.send(CoreMessageBody::MaintenanceChanged { maintenance: self.maintenance_view() });
                false
            }
            None => false,
        };
        if !resumed && !in_grace {
            self.notify_checks();
        }
    }

    fn notify_checks(&mut self) {
        let settings = self.settings.with(|s| s.toasts.clone());
        let repo = self.seen.repo();
        let before = repo.with(|state| state.check_delivery.clone());
        let mut checks = before.clone();
        if !settings.selected_checks_only && !settings.quiet_summary {
            if checks.clear_inactive(&settings) {
                repo.update(|s| s.check_delivery = checks);
                let _ = repo.flush();
            }
            return;
        }
        let toasts = crate::notify::checks::collect(
            &self.store.snapshot(), &settings, &mut checks, chrono::Local::now().fixed_offset(), &mut self.check_budget,
        );
        if checks != before {
            repo.update(|s| s.check_delivery = checks);
            let _ = repo.flush();
        }
        for toast in toasts {
            self.os.toast(toast);
        }
    }

    async fn settings_update(&mut self, patch: serde_json::Value, base: u64) -> crate::err::CmdResult<Settings> {
        // Слить внешнюю правку перед применением (§3.11).
        let _ = self.settings.reload_if_changed();
        let has_paths = patch.get("manifest_paths").is_some();
        if has_paths && base != self.settings.rev() {
            let fresh = self.settings.with(|s| s.with_rev(self.settings.rev()));
            self.outbox.send(CoreMessageBody::SettingsChanged { settings: fresh });
            return Err(crate::err::CoreError::new("stale", "список путей изменён извне — перечитан, проверьте и сохраните ещё раз"));
        }
        let old_paths = self.settings.with(|s| s.manifest_paths.clone());
        // Слияние патча в текущие настройки.
        let mut cur = serde_json::to_value(self.settings.read()).unwrap_or(serde_json::json!({}));
        deep_merge(&mut cur, &patch);
        let merged: Settings = match serde_json::from_value(cur) {
            Ok(s) => s,
            Err(e) => return Err(crate::err::CoreError::invalid(format!("невалидные настройки: {e}"))),
        };
        self.settings.replace(merged).map_err(|e| crate::err::CoreError::os(format!("Настройки не сохранены: {e}")))?;
        let toasts = self.settings.with(|s| s.toasts.clone());
        let seen = self.seen.repo();
        let mut delivery = seen.with(|s| s.check_delivery.clone());
        if delivery.clear_inactive(&toasts) {
            seen.update(|s| s.check_delivery = delivery);
            let _ = seen.flush();
        }
        let new_paths = self.settings.with(|s| s.manifest_paths.clone());
        self.reconfigure_all();
        if new_paths != old_paths {
            self.rescan(false).await;
        }
        let out = self.settings.with(|s| s.with_rev(self.settings.rev()));
        self.outbox.send(CoreMessageBody::SettingsChanged { settings: out.clone() });
        Ok(out)
    }

    fn resolve_local_log_path(&self, id: &ModuleId, file: &str) -> crate::err::CmdResult<std::path::PathBuf> {
        let Some(entry) = self.actors.get(id) else {
            return Err(crate::err::CoreError::not_found("модуль не найден"));
        };
        let Some(spec) = entry.loaded.manifest.logs.iter().find(|l| l.name == file) else {
            return Err(crate::err::CoreError::not_found("файл лога не объявлен в манифесте"));
        };
        if spec.path.is_empty() || spec.path.starts_with("docker:") || spec.path.starts_with("ssh:") {
            return Err(crate::err::CoreError::unsupported("лог читается через агента, локального файла нет"));
        }
        Ok(std::path::PathBuf::from(&spec.path))
    }

    async fn agent_token_set(&mut self, id: &ModuleId, token: &str) -> crate::err::CmdResult<()> {
        crate::secrets::set_token(id.as_str(), token).map_err(|e| if e == "invalid" { crate::err::CoreError::invalid("пустой токен") } else { crate::err::CoreError::os(e) })?;
        // Реконфигурировать актор с новым токеном (пересборка транспорта).
        if let Some(entry) = self.actors.get_mut(id) {
            let poll = self.settings.with(|s| s.poll);
            let toasts = self.settings.with(|s| s.toasts.clone());
            let token = crate::secrets::get_token(id.as_str()).ok();
            entry.has_token = token.is_some();
            let cfg = manifests::to_config(&entry.loaded, &poll, toasts, token);
            let _ = entry.tx.send(ActorMsg::Reconfigure(cfg)).await;
        }
        if self.outbox.has_sink() {
            let agents = self.agents();
            self.outbox.send(CoreMessageBody::AgentsChanged { agents });
        }
        Ok(())
    }

    async fn agent_token_delete(&mut self, id: &ModuleId) -> crate::err::CmdResult<()> {
        crate::secrets::delete_token(id.as_str()).map_err(crate::err::CoreError::os)?;
        if let Some(entry) = self.actors.get_mut(id) {
            let poll = self.settings.with(|s| s.poll);
            let toasts = self.settings.with(|s| s.toasts.clone());
            entry.has_token = false;
            let cfg = manifests::to_config(&entry.loaded, &poll, toasts, None);
            let _ = entry.tx.send(ActorMsg::Reconfigure(cfg)).await;
        }
        if self.outbox.has_sink() {
            let agents = self.agents();
            self.outbox.send(CoreMessageBody::AgentsChanged { agents });
        }
        Ok(())
    }

    fn reconfigure_all(&mut self) {
        let poll = self.settings.with(|s| s.poll);
        let toasts = self.settings.with(|s| s.toasts.clone());
        let tokens: Vec<(ModuleId, Option<secrecy::SecretString>)> = self
            .actors
            .iter()
            .map(|(id, entry)| (id.clone(), self.read_token(&entry.loaded)))
            .collect();
        for (id, token) in tokens {
            if let Some(entry) = self.actors.get_mut(&id) {
                entry.has_token = token.is_some();
                let cfg = manifests::to_config(&entry.loaded, &poll, toasts.clone(), token);
                let _ = entry.tx.try_send(ActorMsg::Reconfigure(cfg));
            }
        }
    }

    fn agents(&self) -> Vec<AgentRow> {
        let mut out: Vec<AgentRow> = self
            .actors
            .values()
            .map(|e| {
                let (state, lints, compat) = self
                    .store
                    .slot(&e.loaded.id)
                    .map(|s| {
                        let v = s.view.lock().unwrap();
                        (v.transport.state, v.transport.lints.clone(), v.transport.compat.clone())
                    })
                    .unwrap_or((TransportStatus::Ok, Vec::new(), Compat::Same));
                manifests::agent_row_loaded(&e.loaded, state, lints, compat, e.has_token)
            })
            .collect();
        for l in self.stopped.values() {
            out.push(manifests::agent_row_loaded(l, TransportStatus::Down, Vec::new(), Compat::Same, false));
        }
        self.seen.repo().with(|s| {
            out.extend(self.failed.iter().map(|f| manifests::agent_row_failed(f, s.manifest_ids.get(&f.source))));
        });
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    fn send_snapshot(&mut self) {
        let settings = self.settings.with(|s| s.with_rev(self.settings.rev()));
        let agents = self.agents();
        let notices = self.notices.clone();
        // Неистёкший неподтверждённый интент переживает перезагрузку WebView (§3.6).
        let pending = self.pending_intent.clone().filter(|p| chrono::DateTime::parse_from_rfc3339(&p.expires_at).map(|e| e > chrono::Utc::now()).unwrap_or(false));
        let maintenance = self.maintenance_view();
        self.outbox.snapshot(&self.store, settings, notices, self.hidden, pending, agents, maintenance);
    }

    fn push_notice(&mut self, key: &str, level: NoticeLevel, text: &str) {
        let notice = Notice { key: key.to_string(), args: Default::default(), level, text: text.to_string(), sticky: false };
        self.outbox.send(CoreMessageBody::Notice(notice));
    }

    async fn shutdown(&mut self) {
        let ids: Vec<ModuleId> = self.actors.keys().cloned().collect();
        for id in ids {
            self.stop_actor(&id).await;
        }
        let _ = self.settings.flush();
        self.seen.flush();
        let deadline = tokio::time::sleep(Duration::from_secs(2));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                _ = &mut deadline => break,
                j = self.set.join_next(), if !self.set.is_empty() => { if j.is_none() { break; } }
            }
        }
    }
}

fn wall_ms() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

/// Глубокое слияние JSON-объектов (патч поверх базы); не-объекты заменяются целиком.
fn deep_merge(base: &mut serde_json::Value, patch: &serde_json::Value) {
    match (base, patch) {
        (serde_json::Value::Object(b), serde_json::Value::Object(p)) => {
            for (k, v) in p {
                deep_merge(b.entry(k.clone()).or_insert(serde_json::Value::Null), v);
            }
        }
        (b, p) => *b = p.clone(),
    }
}

fn stopped_status() -> Status {
    synthetic("внутренняя ошибка, модуль остановлен")
}
fn stalled_status() -> Status {
    Status { status_text: crate::texts::MODULE_STALLED.to_string(), status_detail: "внутренняя задача не отвечает".to_string(), ..synthetic("") }
}
fn synthetic(detail: &str) -> Status {
    Status {
        status: Status5::Suspect,
        status_text: crate::texts::INTERNAL_ERROR.to_string(),
        status_detail: detail.to_string(),
        guard: None,
        uptime_sec: None,
        restarts_24h: None,
        last_restart: None,
        restart_hint: String::new(),
        health_24h: None,
        procs: Vec::new(),
    }
}

fn initial_view(l: &Loaded, read_ms: u64) -> ModuleView {
    let manifest = manifests::manifest_view_parts(&l.manifest, &l.lints, &l.feature_lints, &l.features);
    let (kind, address) = (manifest.transport_kind.clone(), manifest.address.clone());
    ModuleView {
        id: l.id.clone(),
        status: None,
        events: Vec::new(),
        vars: None,
        actions: None,
        data: None,
        jobs: Vec::new(),
        transport: TransportView {
            kind,
            address,
            state: TransportStatus::Ok,
            caps: Caps { put_var: false, reveal: false },
            sections: TransportSections::default(),
            compat: Compat::Same,
            latency_ms: None,
            last_ok: None,
            last_status_at: None,
            last_error: None,
            lints: Vec::new(),
            manifest_error: None,
            restarts: 0,
            acl_fixable: false,
        },
        edits: Vec::new(),
        attn: AttnView { count: 0, err: false, read_ms },
        manifest,
    }
}

/// Загрузить настройки и создать репозитории. Возвращает (settings, seen, edits, notices).
pub fn load_state(dir: &std::path::Path, store_thread: Arc<StoreThread>) -> (Arc<Repository<Settings>>, SharedSeen, SharedEdits, Vec<Notice>) {
    crate::store::repo::cleanup_stale_temps(dir);
    let mut notices = Vec::new();
    let (settings, n1) = Repository::<Settings>::load(dir, RepoConfig { debounce: None, corrupt_notice: "Настройки сброшены: файл повреждён" }, store_thread.clone());
    let (seen_repo, n2) = Repository::load(dir, RepoConfig { debounce: Some(Duration::from_secs(2)), corrupt_notice: "seen-events сброшен" }, store_thread.clone());
    let (edits_repo, n3) = Repository::<EditsState>::load(dir, RepoConfig { debounce: None, corrupt_notice: "метки правок потеряны" }, store_thread);
    for n in [n1, n2, n3].into_iter().flatten() {
        notices.push(notice_from(n));
    }
    (Arc::new(settings), Arc::new(SeenStore::new(seen_repo)), Arc::new(EditsStore::new(edits_repo)), notices)
}

fn notice_from(n: RepoNotice) -> Notice {
    Notice { key: n.key.to_string(), args: Default::default(), level: NoticeLevel::Warn, text: n.text, sticky: true }
}
