//! Outbox (§3.6, ADR-1/26): единственное место сравнения секции с последним отправленным.
//! Пишет `last_sent`, собирает один `Batch` на flush и `Snapshot` при подписке; считает худший статус для трея.

use std::collections::HashMap;
use std::sync::Arc;

use pc_contract::model::{Status, Status5};

use crate::ids::ModuleId;
use crate::ports::{OsPort, Sink, SinkHolder};
use crate::view::{CoreMessageBody, ModulePatch, ModuleView, Notice, PendingIntent, SectionMask};
use crate::view_store::ViewStore;
use crate::store::settings::Settings;

pub struct Outbox {
    last_sent: HashMap<ModuleId, ModuleView>,
    sink: Arc<SinkHolder>,
    os: Arc<dyn OsPort>,
    worst_sent: Option<Status5>,
}

impl Outbox {
    pub fn new(os: Arc<dyn OsPort>, sink: Arc<SinkHolder>) -> Outbox {
        Outbox { last_sent: HashMap::new(), sink, os, worst_sent: None }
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
    pub fn snapshot(&mut self, store: &ViewStore, settings: Settings, notices: Vec<Notice>, hidden: bool, pending: Option<PendingIntent>, agents: Vec<crate::view::AgentRow>) {
        // Снять накопленные dirty, чтобы не переслать те же секции сразу после снапшота.
        let _ = store.take_dirty();
        let modules = store.snapshot();
        self.last_sent = modules.iter().map(|v| (v.id.clone(), v.clone())).collect();
        self.sink.send(CoreMessageBody::Snapshot { modules, agents, settings, notices, hidden, pending_intent: pending });
        self.update_tray();
    }

    pub fn send(&self, body: CoreMessageBody) {
        self.sink.send(body);
    }

    fn worst(&self) -> Option<Status5> {
        self.last_sent
            .values()
            .filter_map(|v| v.status.as_ref().map(Status::status_of))
            .min_by_key(|s| s.rank())
    }

    fn update_tray(&mut self) {
        let worst = self.worst();
        if worst != self.worst_sent {
            self.worst_sent = worst;
            let tooltip = match worst {
                Some(s) => format!("Projects control · {}", s.as_str()),
                None => "Projects control".to_string(),
            };
            self.os.tray(worst, &tooltip);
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
}
