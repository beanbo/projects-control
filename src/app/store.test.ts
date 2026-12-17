import { beforeEach, describe, expect, it } from 'vitest';
import { useStore, type CoreMessage } from './store';
import type { ModulePatch, Status } from '@/bridge/ipc-types';
import snapshot from '../../tests/fixtures/snapshot.json';

const snap = () => ({ ...(snapshot as unknown as CoreMessage) });

function statusPatch(id: string, status: Status5Val): ModulePatch {
  const s: Status = {
    status,
    status_text: status,
    status_detail: '',
    guard: null,
    uptime_sec: null,
    restarts_24h: null,
    last_restart: null,
    restart_hint: '',
    health_24h: null,
    procs: [],
  };
  return { id, status: s } as ModulePatch;
}
type Status5Val = 'err' | 'degraded' | 'suspect' | 'ok' | 'idle';

describe('applyCoreMessage', () => {
  beforeEach(() => {
    useStore.setState({ modules: {}, order: [], lastSeq: 0, incomplete: false, agents: [], settings: null, notices: [] });
  });

  it('Snapshot заполняет модули и порядок', () => {
    useStore.getState().applyCoreMessage(snap());
    const s = useStore.getState();
    expect(Object.keys(s.modules).length).toBe(8);
    expect(s.order[0]).toBe('parking');
    expect(s.lastSeq).toBe(1);
    expect(s.incomplete).toBe(false);
  });

  it('Batch: один set, референс-стабильность несменённых секций', () => {
    useStore.getState().applyCoreMessage(snap());
    const before = useStore.getState().modules;
    const printBefore = before['print'];
    const chBefore = before['cherry'];
    useStore.getState().applyCoreMessage({ type: 'Batch', seq: 2, patches: [statusPatch('print', 'err')] } as CoreMessage);
    const after = useStore.getState().modules;
    expect(after['print'].status!.status).toBe('err');
    // print пересоздан, но его секция transport — прежняя ссылка.
    expect(after['print']).not.toBe(printBefore);
    expect(after['print'].transport).toBe(printBefore.transport);
    // нетронутый модуль — та же ссылка.
    expect(after['cherry']).toBe(chBefore);
  });

  it('разрыв seq → incomplete, сообщения до Snapshot игнорируются', () => {
    useStore.getState().applyCoreMessage(snap());
    useStore.getState().applyCoreMessage({ type: 'Batch', seq: 5, patches: [] } as CoreMessage);
    expect(useStore.getState().incomplete).toBe(true);
    const before = useStore.getState().modules;
    useStore.getState().applyCoreMessage({ type: 'Batch', seq: 6, patches: [statusPatch('print', 'err')] } as CoreMessage);
    expect(useStore.getState().modules).toBe(before);
    // новый Snapshot восстанавливает.
    useStore.getState().applyCoreMessage({ ...snap(), seq: 10 } as CoreMessage);
    expect(useStore.getState().incomplete).toBe(false);
    expect(useStore.getState().lastSeq).toBe(10);
  });

  it('ModuleRemoved убирает модуль и пересчитывает порядок', () => {
    useStore.getState().applyCoreMessage(snap());
    useStore.getState().applyCoreMessage({ type: 'ModuleRemoved', seq: 2, id: 'parking' } as CoreMessage);
    const s = useStore.getState();
    expect(s.modules['parking']).toBeUndefined();
    expect(s.order).not.toContain('parking');
    expect(s.order.length).toBe(7);
  });

  it('MaintenanceChanged обновляет состояние паузы, Notice дедуплицируется и скрывается', () => {
    useStore.getState().applyCoreMessage(snap());
    expect(useStore.getState().maintenance).toEqual({ active: false, until_ms: null });
    useStore.getState().applyCoreMessage({
      type: 'MaintenanceChanged',
      seq: 2,
      maintenance: { active: true, until_ms: null },
    } as CoreMessage);
    expect(useStore.getState().maintenance.active).toBe(true);
    useStore.getState().applyCoreMessage({
      type: 'Notice',
      seq: 3,
      key: 'settings_reloaded',
      args: {},
      level: 'Info',
      text: 'настройки перечитаны',
      sticky: false,
    } as CoreMessage);
    useStore.getState().applyCoreMessage({
      type: 'Notice',
      seq: 4,
      key: 'settings_reloaded',
      args: {},
      level: 'Info',
      text: 'настройки перечитаны',
      sticky: false,
    } as CoreMessage);
    expect(useStore.getState().notices).toHaveLength(1);
    useStore.getState().dismissNotice(0);
    expect(useStore.getState().notices).toHaveLength(0);
  });
});
