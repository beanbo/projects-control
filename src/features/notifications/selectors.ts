/** Непрочитанность (§3.10, §4.1): `received_ms > read_ms`. Единственный предикат в UI. */
import type { AttnView, EventView, ModuleView } from '@/bridge/ipc-types';

export function isUnread(e: EventView, attn: AttnView): boolean {
  return e.level !== 'ok' && Number(e.received_ms) > Number(attn.read_ms);
}

export interface UnreadItem {
  moduleId: string;
  moduleName: string;
  event: EventView;
}

/** Непрочитанные по всем модулям, новые сверху. */
export function selectUnread(modules: Record<string, ModuleView>, order: string[]): UnreadItem[] {
  const out: UnreadItem[] = [];
  for (const id of order) {
    const m = modules[id];
    if (!m) continue;
    for (const e of m.events) {
      if (isUnread(e, m.attn)) out.push({ moduleId: id, moduleName: m.manifest.name, event: e });
    }
  }
  out.sort((a, b) => Number(b.event.received_ms) - Number(a.event.received_ms));
  return out;
}
