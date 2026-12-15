import { describe, expect, it } from 'vitest';
import type { EventView, ModuleView } from '@/bridge/ipc-types';
import snapshot from '../../../tests/fixtures/snapshot.json';
import { selectUnread } from './selectors';

function event(ts: number, received_ms: number, patch: Partial<EventView> = {}): EventView {
  return {
    ts: new Date(ts).toISOString(), ts_ms: ts, received_ms,
    src: 'coordinator', text: 'Error requesting imap data:', dedupe: 'log:imap',
    level: 'err', kind: 'err', repeat: 1, ts_approx: false, ...patch,
  };
}

function moduleView(id: string, events: EventView[], read_ms = 0): ModuleView {
  const sample = (snapshot.modules as unknown as ModuleView[])[0];
  return { ...sample, id, manifest: { ...sample.manifest, name: id }, events,
    attn: { count: events.length, err: true, read_ms } };
}

describe('Центр уведомлений', () => {
  it('пять одинаковых сообщений IMAP занимают одну строку, остальные события видны отдельно', () => {
    const ha = moduleView('home', [
      event(600, 600), event(500, 500), event(400, 400),
      event(350, 350, { src: 'homeassistant', text: 'Task was destroyed', dedupe: 'log:task' }),
      event(300, 300), event(100, 100),
    ]);
    const other = moduleView('other', [
      event(200, 200, { src: 'pc', kind: 'guard', level: 'warn', dedupe: 'pc:status' }),
    ]);
    const groups = selectUnread({ home: ha, other }, ['home', 'other']);
    expect(groups.map((g) => [g.moduleId, g.event.ts_ms, g.count])).toEqual([
      ['home', 600, 5], ['home', 350, 1], ['other', 200, 1],
    ]);
    expect(ha.events).toHaveLength(6);
  });

  it('не объединяет разные источники, уровни, модули и отдельные переходы состояния', () => {
    const home = moduleView('home', [
      event(600, 600),
      event(580, 580, { src: 'other-coordinator' }),
      event(570, 570, { level: 'warn' }),
      event(550, 550, { src: 'pc', kind: 'guard', level: 'warn', dedupe: 'pc:status', text: 'Проверить нечем' }),
      event(530, 530, { src: 'pc', kind: 'guard', level: 'warn', dedupe: 'pc:status', text: 'Работает с проблемой' }),
      event(525, 525, { src: 'pc', kind: 'sys', level: 'ok', dedupe: 'pc:status', text: 'В сети' }),
      event(520, 520, { src: 'pc', kind: 'guard', level: 'warn', dedupe: 'pc:status', text: 'Работает с проблемой' }),
      event(510, 510, { dedupe: null }), event(500, 500, { dedupe: null }),
    ]);
    const other = moduleView('other', [event(590, 590)]);
    const groups = selectUnread({ home, other }, ['home', 'other']);
    expect(groups).toHaveLength(9);
    expect(groups.every((g) => g.count === 1)).toBe(true);
  });

  it('отбирает по времени получения, учитывает repeat и показывает последнее происшествие в группе', () => {
    const home = moduleView('home', [
      event(600, 150),
      event(500, 250),
      event(400, 650, { repeat: 2 }),
      event(350, 700, { level: 'ok' }),
      event(300, 200),
    ], 200);
    const other = moduleView('other', [event(550, 600)]);
    const groups = selectUnread({ home, other }, ['home', 'other']);
    expect(groups.map((g) => [g.moduleId, g.event.ts_ms, g.count])).toEqual([
      ['home', 500, 3], ['other', 550, 1],
    ]);
  });
});
