import { describe, expect, it } from 'vitest';
import type { ModuleView, Proc } from '@/bridge/ipc-types';
import snapshot from '../../../tests/fixtures/snapshot.json';
import { agentReadout, checkIsStale, currentProblems } from './checks';

const stamp = '2026-11-23T05:05:00+03:00';
const now = Date.parse(stamp) + 300_000;
const check: Proc = {
  id: 'disk', name: 'Диск', level: 'ok', state: 'проверен', detail: '',
  checked_at: stamp, fresh_for_sec: 300,
};

function healthy(): ModuleView {
  const modules = snapshot.modules as unknown as ModuleView[];
  const m = structuredClone(modules.find((m) => !m.manifest.planned && m.status)!);
  m.status!.status = 'ok';
  m.status!.procs = [];
  m.transport.state = 'Ok';
  m.transport.sections.status = { state: 'ok' };
  m.transport.last_ok = new Date(now - 5_000).toISOString();
  return m;
}

describe('Текущие проверки', () => {
  it('старый кэш устаревает при свежем ответе агента', () => {
    const m = healthy();
    m.status!.procs = [check];
    expect(agentReadout(m, now)).toBe('Ответ агента 5 с назад');
    expect(currentProblems(m, now)).toMatchObject([{ title: 'Диск', level: 'suspect' }]);
    expect(checkIsStale({ ...check, checked_at: new Date(now + 1).toISOString() }, now)).toBe(true);
    expect(checkIsStale({ name: 'Старый агент', level: 'ok', state: '', detail: '' }, now)).toBe(false);
  });

  it('прочтение не снимает текущую проблему и штатная остановка не попадает в фильтр', () => {
    const m = healthy();
    m.attn.count = 0;
    m.status!.procs = [{ ...check, checked_at: new Date(now).toISOString(), level: 'degraded', next_step: 'Проверить архив' }];
    expect(currentProblems(m, now)).toMatchObject([{ title: 'Диск', level: 'degraded', nextStep: 'Проверить архив' }]);
    m.status!.procs[0].level = 'ok';
    expect(currentProblems(m, now)).toEqual([]);
    m.transport.sections.status = { state: 'err', kind: 'Decode', text: 'агент не отдаёт /status' };
    expect(currentProblems(m, now)).toMatchObject([{ title: 'Проверка агента', level: 'suspect' }]);
    m.status!.status = 'idle';
    expect(currentProblems(m, now)).toEqual([]);
  });
});
