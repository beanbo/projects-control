/** Одно непрерывное окно лога (§4.8, ADR-24): append/prepend/reset, разрыв, лимит, LRU. */
import type { EncodingView, LogLine, LogTailView } from '@/bridge/ipc-types';

export interface LogWindow {
  file: string;
  start: number;
  end: number;
  size: number;
  lines: LogLine[];
  gapBefore: number | null;
  encoding: EncodingView;
  truncatedTop: boolean;
}

const LIMIT = 16 * 65536; // ~1 МБ окна
export const LOG_LRU = 2;

export const logKey = (moduleId: string, file: string) => `${moduleId}|${file}`;

/** Начальное окно из ответа команды log_tail. */
export function fromTail(t: LogTailView): LogWindow {
  return { file: t.file, start: Number(t.start), end: Number(t.end), size: Number(t.size), lines: t.lines, gapBefore: null, encoding: t.encoding, truncatedTop: false };
}

/** Прибавить сверху («ещё 64 КБ ↑»): принимается только примыкающий чанк (chunk.end === start). */
export function prepend(win: LogWindow, chunk: LogTailView): LogWindow | null {
  if (Number(chunk.end) !== win.start) return null; // не примыкает — mock игнорирует before
  const lines = [...chunk.lines, ...win.lines];
  return { ...win, start: Number(chunk.start), lines: trimTop(lines, LIMIT), gapBefore: null, truncatedTop: win.truncatedTop };
}

/** Дописать снизу из LogAppend. */
export function append(win: LogWindow, size: number, range: [number, number], rotated: boolean, encoding: EncodingView, lines: LogLine[]): LogWindow {
  const [from, to] = range;
  if (rotated || from > win.size) {
    return { ...win, start: from, end: to, size, lines, gapBefore: rotated ? null : null, encoding, truncatedTop: false };
  }
  if (from === win.end) {
    const merged = [...win.lines, ...lines];
    return { ...win, end: to, size, encoding, lines: trimTop(merged, LIMIT), truncatedTop: win.truncatedTop || merged.length > win.lines.length + lines.length };
  }
  if (from > win.end) {
    // окно отстало — сброс на новый хвост с маркером пропуска
    return { ...win, start: from, end: to, size, encoding, lines, gapBefore: from - win.end };
  }
  return { ...win, size }; // устаревшее сообщение (from < end) — отброшено
}

function trimTop(lines: LogLine[], limitBytes: number): LogLine[] {
  // грубая оценка ~17 байт/строка минимума не нужна: ограничим числом строк ~15000
  const MAX = Math.floor(limitBytes / 64);
  if (lines.length <= MAX) return lines;
  return lines.slice(lines.length - MAX);
}

/** LRU: оставить не более `LOG_LRU` ключей, сохранив активный. */
export function evict(logs: Record<string, LogWindow>, keep: string): Record<string, LogWindow> {
  const keys = Object.keys(logs);
  if (keys.length <= LOG_LRU) return logs;
  const out: Record<string, LogWindow> = {};
  for (const k of keys.slice(-LOG_LRU + 1)) out[k] = logs[k];
  out[keep] = logs[keep];
  return out;
}
