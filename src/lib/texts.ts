/** Строки, порождаемые UI (§4.7). Строки ядра приходят готовыми (Notice.text, status_text и т. п.). */
import { count, NOUNS } from './format';

export const T = {
  overview: 'Обзор',
  notifications: 'Уведомления',
  settings: 'Настройки',
  guard: 'Сторож',
  noData: 'Нет данных',
  noDataDetail: 'опрос…',
  planned: 'В планах',
  plannedDetail: 'агента ещё нет — модуль объявлен в манифесте, но не подключён',
  legend: {
    err: 'сбой',
    degraded: 'деградация',
    suspect: 'подозрение',
    ok: 'в сети',
    idle: 'остановлен',
  },
} as const;

/** «N/M под присмотром». */
export const guardedText = (guarded: number, total: number): string => (total ? `${guarded}/${total} под присмотром` : '');

/** Сводка Обзора: «8 модулей · 2 сбоя · 1 с проблемами · 4 в порядке · 1 остановлен · 7 в планах».
 *  `total` считает только подключённые модули: те, что в планах, идут отдельным хвостом. */
export function summaryText(counts: { total: number; err: number; problems: number; ok: number; idle: number; planned?: number }): string {
  const parts = [count(counts.total, NOUNS.module)];
  if (counts.err) parts.push(count(counts.err, NOUNS.failure));
  if (counts.problems) parts.push(`${counts.problems} с проблемами`);
  if (counts.ok) parts.push(`${counts.ok} в порядке`);
  if (counts.idle) parts.push(`${counts.idle} ${counts.idle === 1 ? 'остановлен' : 'остановлено'}`);
  if (counts.planned) parts.push(`${counts.planned} в планах`);
  return parts.join(' · ');
}
