/** Полоска здоровья за 24 ч — контракт п. 3: 24 символа, старший слева. */
import type { Status5 } from '@/bridge/ipc-types';

const CHAR: Record<string, Status5> = { g: 'ok', o: 'degraded', y: 'suspect', r: 'err', '.': 'idle' };

export interface HealthBar {
  level: Status5;
  /** '.' — нет данных / idle */
  empty: boolean;
  /** декоративная вариация высоты 0..1, как в макете */
  k: number;
}

/** null → полоску не рисуем. Строка короче 24 дополняется слева точками, длиннее — берётся хвост. */
export function parseHealth(h: string | null | undefined): HealthBar[] | null {
  if (!h) return null;
  const chars = [...h].slice(-24);
  while (chars.length < 24) chars.unshift('.');
  return chars.map((ch, i) => ({
    level: CHAR[ch] ?? 'idle',
    empty: ch === '.' || !(ch in CHAR),
    k: ((i * 7) % 9) / 8,
  }));
}

/** Высота столбика: сайдбар 6+8k (из 14) · плитка 12+20k (из 32) · модуль 16+24k (из 40). */
export const barHeight = (bar: HealthBar, min: number, range: number) => Math.round(min + range * bar.k);
