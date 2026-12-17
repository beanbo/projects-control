import { create } from 'zustand';
import type { AgentRow, CoreMessageBody, LogTailView, MaintenanceView, ModulePatch, ModuleView, Notice, PendingIntent, Settings } from '@/bridge/ipc-types';
import type { UpdateView } from '@/bridge/commands';
import type { Route, ModuleTab } from './ui-slice';
import { reorder } from '@/features/modules/order';
import { resubscribe } from '@/bridge/core';
import { append as logAppend, evict, fromTail, logKey, prepend, type LogWindow } from '@/features/modules/log';

export interface ConfirmState {
  moduleId: string;
  actionId?: string;
  applyRestart?: boolean;
  applyReload?: boolean;
  title: string;
  body: string;
  verb: string;
  danger: boolean;
}

/** Сообщение с `seq` поверх тела ядра (ChannelSink). */
export type CoreMessage = CoreMessageBody & { seq: number };

interface State {
  // поток
  modules: Record<string, ModuleView>;
  order: string[];
  agents: AgentRow[];
  settings: Settings | null;
  notices: Notice[];
  pendingIntent: PendingIntent | null;
  hidden: boolean;
  maintenance: MaintenanceView;
  lastSeq: number;
  incomplete: boolean;
  connected: boolean;
  // ui
  route: Route;
  notifOpen: boolean;
  confirm: ConfirmState | null;
  logs: Record<string, LogWindow>;
  featureBump: Record<string, number>;
  update: UpdateView | null;
  // действия
  applyCoreMessage: (m: CoreMessage) => void;
  setUpdate: (u: UpdateView) => void;
  navigate: (route: Route) => void;
  openModule: (id: string, tab?: ModuleTab) => void;
  toggleNotif: () => void;
  closeNotif: () => void;
  openConfirm: (c: ConfirmState) => void;
  closeConfirm: () => void;
  dismissNotice: (index: number) => void;
  setLogWindow: (moduleId: string, tail: LogTailView) => void;
  prependLog: (moduleId: string, chunk: LogTailView) => boolean;
}

function applyPatch(prev: ModuleView, p: ModulePatch): ModuleView {
  const next: ModuleView = { ...prev };
  if (p.status !== undefined && p.status !== null) next.status = p.status;
  if (p.events != null) next.events = p.events;
  if (p.vars != null) next.vars = p.vars;
  if (p.actions != null) next.actions = p.actions;
  if (p.data !== undefined) next.data = p.data;
  if (p.jobs != null) next.jobs = p.jobs;
  if (p.transport != null) next.transport = p.transport;
  if (p.edits != null) next.edits = p.edits;
  if (p.attn != null) next.attn = p.attn;
  if (p.manifest != null) next.manifest = p.manifest;
  return next;
}

export const useStore = create<State>()((set, get) => ({
  modules: {},
  order: [],
  agents: [],
  settings: null,
  notices: [],
  pendingIntent: null,
  hidden: false,
  maintenance: { active: false, until_ms: null },
  lastSeq: 0,
  incomplete: false,
  connected: false,

  route: { kind: 'overview' },
  notifOpen: false,
  confirm: null,
  logs: {},
  featureBump: {},
  update: null,

  setUpdate: (update) => set({ update }),

  applyCoreMessage: (m) => {
    const s = get();
    if (m.type === 'Snapshot') {
      const modules: Record<string, ModuleView> = {};
      for (const mv of m.modules) modules[mv.id as string] = mv;
      set({
        modules,
        order: reorder([], modules),
        agents: m.agents,
        settings: m.settings,
        notices: m.notices,
        pendingIntent: m.pending_intent,
        hidden: m.hidden,
        maintenance: m.maintenance ?? { active: false, until_ms: null },
        lastSeq: m.seq,
        incomplete: false,
        connected: true,
      });
      return;
    }
    // Разрыв seq → пометить неполным и переподписаться; сообщения до Snapshot игнорируются.
    if (s.incomplete) return;
    if (m.seq <= s.lastSeq || m.seq !== s.lastSeq + 1) {
      set({ incomplete: true });
      void resubscribe();
      return;
    }
    switch (m.type) {
      case 'Batch': {
        const modules = { ...s.modules };
        for (const p of m.patches) {
          const id = p.id as string;
          if (modules[id]) modules[id] = applyPatch(modules[id], p);
        }
        set({ modules, order: reorder(s.order, modules), lastSeq: m.seq });
        break;
      }
      case 'ModuleAdded': {
        const modules = { ...s.modules, [m.module.id as string]: m.module };
        set({ modules, order: reorder(s.order, modules), lastSeq: m.seq });
        break;
      }
      case 'ModuleRemoved': {
        const modules = { ...s.modules };
        delete modules[m.id as string];
        set({ modules, order: reorder(s.order, modules), lastSeq: m.seq });
        break;
      }
      case 'AgentsChanged':
        set({ agents: m.agents, lastSeq: m.seq });
        break;
      case 'SettingsChanged':
        set({ settings: m.settings, lastSeq: m.seq });
        break;
      case 'Notice': {
        const notice: Notice = { key: m.key, args: m.args, level: m.level, text: m.text, sticky: m.sticky };
        const dup = s.notices.some((n) => n.key === notice.key && n.text === notice.text);
        set({ notices: dup ? s.notices : [...s.notices, notice], lastSeq: m.seq });
        break;
      }
      case 'VisibilityChanged':
        set({ hidden: m.hidden, lastSeq: m.seq });
        break;
      case 'MaintenanceChanged':
        set({ maintenance: m.maintenance, lastSeq: m.seq });
        break;
      case 'LogAppend': {
        const key = logKey(m.id as string, m.file);
        const win = s.logs[key];
        if (win) {
          const next = logAppend(win, Number(m.size), [Number(m.range[0]), Number(m.range[1])], m.rotated, m.encoding, m.lines);
          set({ logs: { ...s.logs, [key]: next }, lastSeq: m.seq });
        } else {
          set({ lastSeq: m.seq });
        }
        break;
      }
      case 'UiIntent':
        set({ pendingIntent: m.pending, lastSeq: m.seq });
        break;
      case 'FeatureChanged': {
        const key = `${m.feature}:${m.id as string}`;
        set({ featureBump: { ...s.featureBump, [key]: (s.featureBump[key] ?? 0) + 1 }, lastSeq: m.seq });
        break;
      }
      default:
        set({ lastSeq: (m as CoreMessage).seq });
    }
  },

  navigate: (route) => set({ route, notifOpen: false, confirm: null }),
  openModule: (id, tab = 'state') => set({ route: { kind: 'module', id, tab }, notifOpen: false }),
  toggleNotif: () => set((s) => ({ notifOpen: !s.notifOpen })),
  closeNotif: () => set({ notifOpen: false }),
  openConfirm: (c) => set({ confirm: c }),
  closeConfirm: () => set({ confirm: null }),
  dismissNotice: (index) => set((s) => ({ notices: s.notices.filter((_, i) => i !== index) })),
  setLogWindow: (moduleId, tail) => {
    const key = logKey(moduleId, tail.file);
    set((s) => ({ logs: evict({ ...s.logs, [key]: fromTail(tail) }, key) }));
  },
  prependLog: (moduleId, chunk) => {
    const key = logKey(moduleId, chunk.file);
    const win = get().logs[key];
    if (!win) return false;
    const next = prepend(win, chunk);
    if (!next) return false;
    set((s) => ({ logs: { ...s.logs, [key]: next } }));
    return true;
  },
}));
