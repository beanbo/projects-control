/** Константы статусов (app-spec.md п. 2). Типы — из сгенерированных `ipc-types`. */
import type { Status5 } from '@/bridge/ipc-types';

/** Порядок серьёзности: err 0 → degraded 1 → suspect 2 → ok 3 → idle 4; «нет данных» — 5 (§4.5). */
export const SEVERITY: Record<Status5, number> = { err: 0, degraded: 1, suspect: 2, ok: 3, idle: 4 };
export const NO_DATA_RANK = 5;
/** Модуль в планах: агента ещё нет, место — после всех подключённых. */
export const PLANNED_RANK = 6;
export const STATUS_ORDER: readonly Status5[] = ['err', 'degraded', 'suspect', 'ok', 'idle'];

export const STATUS_LEGEND: Record<Status5, string> = {
  err: 'сбой',
  degraded: 'деградация',
  suspect: 'подозрение',
  ok: 'в сети',
  idle: 'остановлен',
};

export const statusColor = (s: Status5) => `var(--${s})`;
export const statusBg = (s: Status5) => `var(--${s}-bg)`;
