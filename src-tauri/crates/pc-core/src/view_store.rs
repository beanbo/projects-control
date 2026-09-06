//! `ViewStore` (§3.2, §3.6): секции модулей + `override_status` + `dirty`-маска.
//! Три писателя, три поля: секции — актор; `override_status` — сторож/Registry; сравнение — только outbox.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, RwLock};

use pc_contract::model::Status;

use crate::ids::ModuleId;
use crate::view::{ModuleView, SectionMask};

pub struct ModuleSlot {
    /// Пишет только актор (все секции, кроме `override_status`).
    pub view: Mutex<ModuleView>,
    /// Пишет только сторож/Registry.
    pub override_status: Mutex<Option<Status>>,
    dirty: AtomicU32,
}

impl ModuleSlot {
    fn new(view: ModuleView) -> ModuleSlot {
        ModuleSlot { view: Mutex::new(view), override_status: Mutex::new(None), dirty: AtomicU32::new(0) }
    }
    pub fn mark(&self, mask: SectionMask) {
        self.dirty.fetch_or(mask.bits(), Ordering::SeqCst);
    }
    fn take_dirty(&self) -> SectionMask {
        SectionMask::from_bits_truncate(self.dirty.swap(0, Ordering::SeqCst))
    }
    /// Составная секция `status` = override поверх секции актора.
    pub fn composed_status(&self) -> Option<Status> {
        self.override_status.lock().unwrap().clone().or_else(|| self.view.lock().unwrap().status.clone())
    }
}

#[derive(Default)]
pub struct ViewStore {
    modules: RwLock<HashMap<ModuleId, std::sync::Arc<ModuleSlot>>>,
    /// Порядок вставки — для стабильного `Snapshot` (UI всё равно сортирует сам).
    order: RwLock<Vec<ModuleId>>,
}

impl ViewStore {
    pub fn new() -> ViewStore {
        ViewStore::default()
    }

    pub fn insert(&self, id: ModuleId, view: ModuleView) {
        let slot = std::sync::Arc::new(ModuleSlot::new(view));
        let mut m = self.modules.write().unwrap();
        if m.insert(id.clone(), slot).is_none() {
            self.order.write().unwrap().push(id);
        }
    }

    pub fn remove(&self, id: &ModuleId) {
        self.modules.write().unwrap().remove(id);
        self.order.write().unwrap().retain(|x| x != id);
    }

    pub fn contains(&self, id: &ModuleId) -> bool {
        self.modules.read().unwrap().contains_key(id)
    }

    pub fn slot(&self, id: &ModuleId) -> Option<std::sync::Arc<ModuleSlot>> {
        self.modules.read().unwrap().get(id).cloned()
    }

    /// Изменить секции модуля актором; `f` возвращает маску изменённых секций.
    pub fn update(&self, id: &ModuleId, f: impl FnOnce(&mut ModuleView) -> SectionMask) {
        if let Some(slot) = self.slot(id) {
            let mask = {
                let mut v = slot.view.lock().unwrap();
                f(&mut v)
            };
            slot.mark(mask);
        }
    }

    /// Записать/снять `override_status` (сторож/Registry), пометить STATUS.
    pub fn set_override(&self, id: &ModuleId, status: Option<Status>) {
        if let Some(slot) = self.slot(id) {
            *slot.override_status.lock().unwrap() = status;
            slot.mark(SectionMask::STATUS);
        }
    }

    /// Полный снимок всех модулей (status = составной).
    pub fn snapshot(&self) -> Vec<ModuleView> {
        let m = self.modules.read().unwrap();
        let order = self.order.read().unwrap();
        order
            .iter()
            .filter_map(|id| m.get(id))
            .map(|slot| {
                let mut v = slot.view.lock().unwrap().clone();
                if let Some(ov) = slot.override_status.lock().unwrap().clone() {
                    v.status = Some(ov);
                }
                v
            })
            .collect()
    }

    /// Снять dirty-маски всех модулей (шаг 1 flush). Возвращает (id, mask, составной ModuleView).
    pub fn take_dirty(&self) -> Vec<(ModuleId, SectionMask, ModuleView)> {
        let m = self.modules.read().unwrap();
        let order = self.order.read().unwrap();
        let mut out = Vec::new();
        for id in order.iter() {
            if let Some(slot) = m.get(id) {
                let mask = slot.take_dirty();
                if mask.is_empty() {
                    continue;
                }
                let mut v = slot.view.lock().unwrap().clone();
                if let Some(ov) = slot.override_status.lock().unwrap().clone() {
                    v.status = Some(ov);
                }
                out.push((id.clone(), mask, v));
            }
        }
        out
    }
}
