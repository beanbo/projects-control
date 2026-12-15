/** Непрочитанность (§3.10, §4.1): `received_ms > read_ms`. Единственный предикат в UI. */
import type { AttnView, EventView, ModuleView } from '@/bridge/ipc-types';

export function isUnread(e: EventView, attn: AttnView): boolean {
  return e.level !== 'ok' && Number(e.received_ms) > Number(attn.read_ms);
}

export interface UnreadGroup {
  key: string;
  moduleId: string;
  moduleName: string;
  event: EventView;
  count: number;
  lastReceivedMs: number;
}

/** Повторы в центре уведомлений. Подробная лента хранит отдельные события. */
export function selectUnread(modules: Record<string, ModuleView>, order: string[]): UnreadGroup[] {
  const groups = new Map<string, UnreadGroup>();
  for (const id of order) {
    const m = modules[id];
    if (!m) continue;
    for (const [index, e] of m.events.entries()) {
      if (!isUnread(e, m.attn)) continue;
      // Служебные ключи могут обозначать разные эпизоды, а без ключа
      // агент не сообщил, что сообщения можно считать повторами.
      const key = e.dedupe && !e.dedupe.startsWith('pc:')
        ? JSON.stringify([id, e.src, e.kind, e.level, e.dedupe])
        : JSON.stringify([id, e.ts, e.received_ms, index]);
      const receivedMs = Number(e.received_ms);
      const repeats = Math.max(1, e.repeat ?? 1);
      const group = groups.get(key);
      if (!group) {
        groups.set(key, { key, moduleId: id, moduleName: m.manifest.name, event: e, count: repeats, lastReceivedMs: receivedMs });
        continue;
      }
      group.count += repeats;
      group.lastReceivedMs = Math.max(group.lastReceivedMs, receivedMs);
      if (e.ts_ms > group.event.ts_ms || (e.ts_ms === group.event.ts_ms && receivedMs > Number(group.event.received_ms))) {
        group.event = e;
      }
    }
  }
  return [...groups.values()].sort((a, b) => b.lastReceivedMs - a.lastReceivedMs || b.event.ts_ms - a.event.ts_ms);
}
