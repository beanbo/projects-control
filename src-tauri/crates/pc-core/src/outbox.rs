//! Outbox (§3.6, ADR-1/26): единственное место сравнения секции с последним отправленным.
//! Пишет `last_sent`, собирает один `Batch` на flush и `Snapshot` при подписке; считает худший статус для трея.

use std::collections::HashMap;
use std::sync::Arc;

use pc_contract::model::{ActionKind, Status, Status5};

use crate::ids::ModuleId;
use crate::ports::{OsPort, Sink, SinkHolder, TrayAction, TrayModule, TrayView};
use crate::view::{CoreMessageBody, MaintenanceView, ModulePatch, ModuleView, Notice, PendingIntent, SectionMask};
use crate::view_store::ViewStore;
use crate::store::settings::Settings;

pub struct Outbox {
    last_sent: HashMap<ModuleId, ModuleView>,
    sink: Arc<SinkHolder>,
    os: Arc<dyn OsPort>,
    tray_sent: TrayView,
}

impl Outbox {
    pub fn new(os: Arc<dyn OsPort>, sink: Arc<SinkHolder>) -> Outbox {
        Outbox { last_sent: HashMap::new(), sink, os, tray_sent: TrayView::default() }
    }

    pub fn set_sink(&mut self, sink: Arc<dyn Sink>) {
        self.sink.set(sink);
    }

    pub fn has_sink(&self) -> bool {
        self.sink.has()
    }

    fn diff_patch(id: ModuleId, mask: SectionMask, new: &ModuleView, prev: Option<&ModuleView>) -> ModulePatch {
        let mut p = ModulePatch::new(id);
        let changed = |sel: SectionMask, differs: bool| mask.contains(sel) && differs;
        macro_rules! sect {
            ($bit:expr, $field:ident) => {
                changed($bit, prev.map(|q| q.$field != new.$field).unwrap_or(true))
            };
        }
        if sect!(SectionMask::STATUS, status) {
            p.status = new.status.clone();
        }
        if sect!(SectionMask::EVENTS, events) {
            p.events = Some(new.events.clone());
        }
        if sect!(SectionMask::VARS, vars) {
            p.vars = new.vars.clone();
        }
        if sect!(SectionMask::ACTIONS, actions) {
            p.actions = new.actions.clone();
        }
        if sect!(SectionMask::DATA, data) {
            p.data = Some(new.data.clone());
        }
        if sect!(SectionMask::JOBS, jobs) {
            p.jobs = Some(new.jobs.clone());
        }
        if sect!(SectionMask::TRANSPORT, transport) {
            p.transport = Some(new.transport.clone());
        }
        if sect!(SectionMask::EDITS, edits) {
            p.edits = Some(new.edits.clone());
        }
        if sect!(SectionMask::ATTN, attn) {
            p.attn = Some(new.attn.clone());
        }
        if sect!(SectionMask::MANIFEST, manifest) {
            p.manifest = Some(new.manifest.clone());
        }
        p
    }

    /// Один flush: собрать `Batch` из изменившихся секций, обновить `last_sent`, обновить трей.
    pub fn flush(&mut self, store: &ViewStore) {
        let dirty = store.take_dirty();
        if dirty.is_empty() {
            return;
        }
        let mut patches = Vec::new();
        for (id, mask, view) in dirty {
            let prev = self.last_sent.get(&id);
            let patch = Self::diff_patch(id.clone(), mask, &view, prev);
            if !patch.is_empty() {
                patches.push(patch);
            }
            self.last_sent.insert(id, view);
        }
        if !patches.is_empty() {
            self.sink.send(CoreMessageBody::Batch { patches });
        }
        self.update_tray();
    }

    /// Собрать `Snapshot` из `ViewStore`, переписать `last_sent`, отправить (ADR-26).
    #[allow(clippy::too_many_arguments)]
    pub fn snapshot(
        &mut self,
        store: &ViewStore,
        settings: Settings,
        notices: Vec<Notice>,
        hidden: bool,
        pending: Option<PendingIntent>,
        agents: Vec<crate::view::AgentRow>,
        maintenance: MaintenanceView,
    ) {
        // Снять накопленные dirty, чтобы не переслать те же секции сразу после снапшота.
        let _ = store.take_dirty();
        let modules = store.snapshot();
        self.last_sent = modules.iter().map(|v| (v.id.clone(), v.clone())).collect();
        self.sink.send(CoreMessageBody::Snapshot { modules, agents, settings, notices, hidden, pending_intent: pending, maintenance });
        self.update_tray();
    }

    pub fn send(&self, body: CoreMessageBody) {
        self.sink.send(body);
    }

    /// Зарегистрировать добавленный модуль в `last_sent`, уведомить UI и обновить трей (§3.2, §3.6).
    pub fn add_module(&mut self, module: ModuleView) {
        self.last_sent.insert(module.id.clone(), module.clone());
        if self.has_sink() {
            self.sink.send(CoreMessageBody::ModuleAdded { module });
        }
        self.update_tray();
    }

    /// Убрать удалённый модуль из `last_sent`, уведомить UI и пересчитать трей (§3.2, §3.6).
    pub fn remove_module(&mut self, id: &ModuleId) {
        self.last_sent.remove(id);
        if self.has_sink() {
            self.sink.send(CoreMessageBody::ModuleRemoved { id: id.clone() });
        }
        self.update_tray();
    }

    fn worst(&self) -> Option<Status5> {
        self.last_sent
            .values()
            .filter_map(|v| v.status.as_ref().map(Status::status_of))
            .min_by_key(|s| s.rank())
    }

    /// Порядок сайдбара (§5.5): rank asc, attn desc, name asc. Зеркало `order.ts`.
    fn order_rank(v: &ModuleView) -> u8 {
        if v.manifest.planned {
            6
        } else {
            v.status.as_ref().map(|s| s.status.rank()).unwrap_or(5)
        }
    }

    /// RFC3339 → локальные `ЧЧ:ММ`.
    fn hhmm(ts: Option<&str>) -> Option<String> {
        let t = chrono::DateTime::parse_from_rfc3339(ts?).ok()?;
        Some(t.with_timezone(&chrono::Local).format("%H:%M").to_string())
    }

    fn tray_module(v: &ModuleView) -> TrayModule {
        let st = v.status.as_ref();
        let hint = st.map(|s| s.restart_hint.clone()).unwrap_or_default();
        let actions: Vec<TrayAction> = v
            .actions
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(|a| TrayAction {
                id: a.id.clone(),
                label: a.label.clone(),
                hint: if a.kind == ActionKind::Primary { hint.clone() } else { String::new() },
                enabled: true,
            })
            .collect();
        // Причина берётся из того же источника, что и кнопки модуля: список действий агента.
        let actions_blocked = if !actions.is_empty() {
            None
        } else if v.manifest.planned {
            Some("нет агента".to_string())
        } else if v.transport.state == crate::view::TransportStatus::Down {
            Some("нет связи".to_string())
        } else {
            Some("только чтение".to_string())
        };
        TrayModule {
            id: v.id.clone(),
            name: v.manifest.name.clone(),
            status: st.map(|s| s.status),
            status_text: st.map(|s| s.status_text.clone()).unwrap_or_default(),
            status_detail: st.map(|s| s.status_detail.clone()).unwrap_or_default(),
            attn: v.attn.count,
            polled_at: Self::hhmm(v.transport.last_ok.as_deref()),
            actions,
            actions_blocked,
        }
    }

    /// Снимок для трея по `last_sent` — то же, что видит UI (§3.6).
    fn tray_view(&self) -> TrayView {
        let mut list: Vec<&ModuleView> = self.last_sent.values().collect();
        list.sort_by(|a, b| {
            Self::order_rank(a)
                .cmp(&Self::order_rank(b))
                .then_with(|| b.attn.count.cmp(&a.attn.count))
                .then_with(|| a.manifest.name.cmp(&b.manifest.name))
        });
        let polled_at = Self::hhmm(list.iter().filter_map(|v| v.transport.last_ok.as_deref()).max());
        TrayView {
            modules: list.iter().map(|v| Self::tray_module(v)).collect(),
            worst: self.worst(),
            attn_total: list.iter().map(|v| v.attn.count).sum(),
            polled_at,
        }
    }

    fn update_tray(&mut self) {
        let view = self.tray_view();
        if view != self.tray_sent {
            self.tray_sent = view;
            self.os.tray(&self.tray_sent);
        }
    }
}

trait StatusExt {
    fn status_of(&self) -> Status5;
}
impl StatusExt for Status {
    fn status_of(&self) -> Status5 {
        self.status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    use pc_contract::model::{Kind, Level, Status};

    use crate::ids::ModuleId;
    use crate::ports::NullOs;
    use crate::view::{AttnView, EventView, ModuleView, SectionMask};

    #[derive(Default)]
    struct CapSink(Mutex<Vec<CoreMessageBody>>);
    impl Sink for CapSink {
        fn send(&self, body: CoreMessageBody) {
            self.0.lock().unwrap().push(body);
        }
    }

    fn status(s: Status5) -> Status {
        Status {
            status: s,
            status_text: s.as_str().into(),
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

    fn setup() -> (Arc<ViewStore>, Outbox, Arc<CapSink>) {
        let store = Arc::new(ViewStore::new());
        store.insert(ModuleId::new("m"), ModuleView::empty(ModuleId::new("m"), "M", "http", "http://127.0.0.1:1"));
        let holder = crate::ports::SinkHolder::new();
        let mut outbox = Outbox::new(Arc::new(NullOs), holder);
        let sink = Arc::new(CapSink::default());
        outbox.set_sink(sink.clone());
        (store, outbox, sink)
    }

    #[test]
    fn section_roundtrip_all_bits() {
        let (store, mut outbox, sink) = setup();
        let id = ModuleId::new("m");
        store.update(&id, |v| {
            v.status = Some(status(Status5::Ok));
            v.events = vec![EventView { ts: "t".into(), ts_ms: 1, level: Level::Err, kind: Kind::Err, src: "s".into(), text: "x".into(), dedupe: None, repeat: 1, received_ms: 1, ts_approx: false }];
            v.vars = Some(vec![]);
            v.actions = Some(vec![]);
            v.data = None;
            v.jobs = vec![];
            v.edits = vec![];
            v.attn = AttnView { count: 1, err: true, read_ms: 0 };
            SectionMask::all()
        });
        outbox.flush(&store);
        let msgs = sink.0.lock().unwrap();
        assert_eq!(msgs.len(), 1);
        let CoreMessageBody::Batch { patches } = &msgs[0] else { panic!("не Batch") };
        assert_eq!(patches.len(), 1);
        let p = &patches[0];
        assert!(p.status.is_some() && p.events.is_some() && p.vars.is_some() && p.actions.is_some());
        assert!(p.data.is_some() && p.jobs.is_some() && p.transport.is_some() && p.edits.is_some());
        assert!(p.attn.is_some() && p.manifest.is_some());
    }

    #[test]
    fn only_changed_section_sent_and_empty_flush_silent() {
        let (store, mut outbox, sink) = setup();
        let id = ModuleId::new("m");
        // Первый flush: полный набор (новый модуль).
        store.update(&id, |v| {
            v.status = Some(status(Status5::Ok));
            SectionMask::STATUS
        });
        outbox.flush(&store);
        // Пустой flush — молчание.
        outbox.flush(&store);
        // Меняем только статус.
        store.update(&id, |v| {
            v.status = Some(status(Status5::Err));
            SectionMask::STATUS
        });
        outbox.flush(&store);
        let msgs = sink.0.lock().unwrap();
        assert_eq!(msgs.len(), 2, "пустой flush не должен слать");
        let CoreMessageBody::Batch { patches } = &msgs[1] else { panic!() };
        assert_eq!(patches[0].status.as_ref().unwrap().status, Status5::Err);
        assert!(patches[0].transport.is_none());
    }

    #[test]
    fn override_composes_over_section() {
        let (store, mut outbox, sink) = setup();
        let id = ModuleId::new("m");
        store.update(&id, |v| {
            v.status = Some(status(Status5::Ok));
            SectionMask::STATUS
        });
        outbox.flush(&store);
        // Сторож ставит override suspect.
        store.set_override(&id, Some(status(Status5::Suspect)));
        outbox.flush(&store);
        // Снятие override при неизменной секции актора → патч со статусом актора (ok).
        store.set_override(&id, None);
        outbox.flush(&store);
        let msgs = sink.0.lock().unwrap();
        let last = msgs.last().unwrap();
        let CoreMessageBody::Batch { patches } = last else { panic!() };
        assert_eq!(patches[0].status.as_ref().unwrap().status, Status5::Ok);
    }

    #[derive(Default)]
    struct CapOs(Mutex<Vec<TrayView>>);
    impl OsPort for CapOs {
        fn tray(&self, view: &TrayView) {
            self.0.lock().unwrap().push(view.clone());
        }
    }

    #[test]
    fn remove_module_drops_from_tray_and_recomputes_worst() {
        let store = Arc::new(ViewStore::new());
        let ok_id = ModuleId::new("ok_mod");
        let bad_id = ModuleId::new("bad_mod");
        store.insert(ok_id.clone(), ModuleView::empty(ok_id.clone(), "Ok", "http", "http://127.0.0.1:1"));
        store.insert(bad_id.clone(), ModuleView::empty(bad_id.clone(), "Bad", "http", "http://127.0.0.1:2"));
        let os = Arc::new(CapOs::default());
        let holder = crate::ports::SinkHolder::new();
        let mut outbox = Outbox::new(os.clone(), holder);
        let sink = Arc::new(CapSink::default());
        outbox.set_sink(sink.clone());

        store.update(&ok_id, |v| {
            v.status = Some(status(Status5::Ok));
            SectionMask::STATUS
        });
        store.update(&bad_id, |v| {
            v.status = Some(status(Status5::Degraded));
            SectionMask::STATUS
        });
        outbox.flush(&store);
        assert_eq!(os.0.lock().unwrap().last().unwrap().worst, Some(Status5::Degraded));

        store.remove(&bad_id);
        outbox.remove_module(&bad_id);
        let trays = os.0.lock().unwrap();
        let last = trays.last().unwrap();
        assert_eq!(last.worst, Some(Status5::Ok));
        assert_eq!(last.modules.len(), 1);
        assert_eq!(last.modules[0].id, ok_id);
        assert!(matches!(
            sink.0.lock().unwrap().last(),
            Some(CoreMessageBody::ModuleRemoved { id }) if id == &bad_id
        ));
    }
}
