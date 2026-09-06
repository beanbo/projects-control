import { describe, expect, it } from 'vitest';
import type { ModuleView, Status5 } from '@/bridge/ipc-types';
import { computeOrder, reorder } from './order';
import snapshot from '../../../tests/fixtures/snapshot.json';
import acceptanceOrder from '../../../tests/fixtures/acceptance-order.json';
import sortingCases from '../../../tests/fixtures/sorting-cases.json';

function mv(id: string, status: Status5 | null, attn: number, name: string): ModuleView {
  return {
    id,
    status: status ? ({ status } as ModuleView['status']) : null,
    attn: { count: attn, err: false, read_ms: 0 },
    manifest: { name } as ModuleView['manifest'],
  } as ModuleView;
}

function toMap(list: ModuleView[]): Record<string, ModuleView> {
  return Object.fromEntries(list.map((m) => [m.id as string, m]));
}

describe('order.ts', () => {
  it('приёмка 1: порядок плиток на реальном snapshot = acceptance-order', () => {
    const modules = toMap(snapshot.modules as unknown as ModuleView[]);
    expect(computeOrder(modules)).toEqual(acceptanceOrder);
  });

  it('ранги в порядке не убывают (группировка по статусам как в макете)', () => {
    const modules = toMap(snapshot.modules as unknown as ModuleView[]);
    const order = computeOrder(modules);
    const sev: Record<string, number> = { err: 0, degraded: 1, suspect: 2, ok: 3, idle: 4 };
    const ranks = order.map((id) => (modules[id].status ? sev[modules[id].status!.status] : 5));
    expect(ranks).toEqual([...ranks].sort((a, b) => a - b));
  });

  it('sorting-cases', () => {
    for (const c of sortingCases as Array<{ name: string; modules: Array<{ id: string; status: Status5 | null; attn: number; name: string }>; expected: string[] }>) {
      const modules = toMap(c.modules.map((m) => mv(m.id, m.status, m.attn, m.name)));
      expect(computeOrder(modules), c.name).toEqual(c.expected);
    }
  });

  it('стабильная ссылка: 100 патчей attn без смены rank → тот же массив order', () => {
    const modules = toMap([mv('a', 'ok', 0, 'A'), mv('b', 'ok', 0, 'B')]);
    let order = computeOrder(modules);
    const first = order;
    for (let i = 0; i < 100; i++) {
      modules['a'] = { ...modules['a'], attn: { count: i, err: false, read_ms: 0 } };
      order = reorder(order, modules);
    }
    // attn 'a' обгонит 'b' — порядок изменится один раз, но повторные равные пересчёты дают тот же массив.
    const stable = reorder(order, modules);
    expect(stable).toBe(order);
    expect(first).toEqual(['a', 'b']);
  });
});
