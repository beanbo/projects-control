/** Строки, порождаемые UI (§4.7). Строки ядра приходят готовыми (Notice.text, status_text и т. п.). */
import { count, NOUNS, pluralWord } from './format';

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

/** Режимы применения переменной — слова из макета (APPLY). Цвет — классом `apply--<режим>`. */
const APPLY: Record<string, string> = {
  restart: 'перезапуск',
  live: 'на лету',
  reload: 'reload',
  manual: 'руками',
  locked: 'не менять',
};

/** Режим применения по-русски; незнакомый режим показываем как есть. */
export const applyLabel = (apply: string): string => APPLY[apply] ?? apply;

/** Подсказка под полем правки: когда изменение вступит в силу. */
export const applyHint = (apply: string): string =>
  ({ restart: 'применится после перезапуска', live: 'применится сразу', reload: 'применится после перезагрузки' })[apply] ??
  `применится: ${applyLabel(apply)}`;

/** «1 непрочитанное событие» · «5 непрочитанных событий» — шапка центра уведомлений. */
export const unreadText = (n: number): string =>
  `${count(n, NOUNS.unread)} ${pluralWord(n, NOUNS.event)}`;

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
