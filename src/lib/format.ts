/** Склонения, числа, время — app-spec.md п. 5. */

const NBSP = ' ';
const MINUS = '−';
type Forms = readonly [string, string, string];

export const NOUNS = {
  module: ['модуль', 'модуля', 'модулей'],
  event: ['событие', 'события', 'событий'],
  failure: ['сбой', 'сбоя', 'сбоев'],
  change: ['изменение', 'изменения', 'изменений'],
  secret: ['секрет', 'секрета', 'секретов'],
  line: ['строка', 'строки', 'строк'],
  restart: ['рестарт', 'рестарта', 'рестартов'],
  minute: ['минута', 'минуты', 'минут'],
  ticket: ['тикет', 'тикета', 'тикетов'],
  /** Прилагательное перед словом «событие»: 1 непрочитанное · 2 непрочитанных · 5 непрочитанных. */
  unread: ['непрочитанное', 'непрочитанных', 'непрочитанных'],
} as const satisfies Record<string, Forms>;

/** Форма слова для числа n: 1 событие / 2 события / 5 событий. */
export function pluralWord(n: number, forms: Forms): string {
  const a = Math.abs(Math.trunc(n));
  const m10 = a % 10;
  const m100 = a % 100;
  if (m10 === 1 && m100 !== 11) return forms[0];
  if (m10 >= 2 && m10 <= 4 && (m100 < 12 || m100 > 14)) return forms[1];
  return forms[2];
}

/** «8 модулей», «1 сбой» — число + слово, неразрывный пробел. */
export function count(n: number, forms: Forms): string {
  return `${fmtInt(n)}${NBSP}${pluralWord(n, forms)}`;
}

const pad = (n: number) => String(n).padStart(2, '0');

/** Целое с пробелом-разделителем тысяч. */
export function fmtInt(n: number): string {
  const s = String(Math.trunc(Math.abs(n)));
  const grouped = s.replace(/\B(?=(\d{3})+(?!\d))/g, NBSP);
  return (n < 0 ? MINUS : '') + grouped;
}

/** Дробное: пробел в тысячах, запятая в дробях. */
export function fmtNum(n: number, digits = 1): string {
  const fixed = Math.abs(n).toFixed(digits);
  const [i, f] = fixed.split('.');
  return (n < 0 ? MINUS : '') + fmtInt(Number(i)) + (f ? ',' + f : '');
}

function sameDay(a: Date, b: Date): boolean {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}

/** HH:MM сегодня · «вчера HH:MM» · DD.MM старше. */
export function fmtTime(iso: string | null | undefined, now: Date = new Date()): string {
  if (!iso) return '';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  if (sameDay(d, now)) return hm;
  const y = new Date(now);
  y.setDate(y.getDate() - 1);
  if (sameDay(d, y)) return `вчера ${hm}`;
  return `${pad(d.getDate())}.${pad(d.getMonth() + 1)}`;
}

/** DD.MM HH:MM — для последнего рестарта и подписей. */
export function fmtDateTime(iso: string | null | undefined): string {
  if (!iso) return '';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return `${pad(d.getDate())}.${pad(d.getMonth() + 1)} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** Аптайм: «2д 19ч» · «5ч 12м» · «42м». */
export function fmtDuration(sec: number | null | undefined): string {
  if (sec == null || !Number.isFinite(sec) || sec < 0) return '';
  const d = Math.floor(sec / 86400);
  const h = Math.floor((sec % 86400) / 3600);
  const m = Math.floor((sec % 3600) / 60);
  if (d > 0) return `${d}д ${h}ч`;
  if (h > 0) return `${h}ч ${m}м`;
  return `${m}м`;
}

/** «12 мин» / «1 ч 05 мин» — для «агент не отвечает N мин». */
export function fmtMinutes(min: number): string {
  if (min < 60) return `${fmtInt(min)}${NBSP}мин`;
  return `${Math.floor(min / 60)}${NBSP}ч ${pad(min % 60)}${NBSP}мин`;
}
