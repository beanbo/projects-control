/** Лёгкая расчётная модель виртуализации строк консоли логов без внешних зависимостей. */

export interface VirtualWindow {
  start: number;
  end: number;
  topPad: number;
  bottomPad: number;
}

export const LOG_VIRTUAL_THRESHOLD = 160;
export const LOG_ROW_HEIGHT = 24;
export const LOG_OVERSCAN = 24;

export function computeVirtualWindow(
  total: number,
  scrollTop: number,
  viewportHeight: number,
  rowHeight = LOG_ROW_HEIGHT,
  overscan = LOG_OVERSCAN,
): VirtualWindow {
  if (total <= 0) {
    return { start: 0, end: 0, topPad: 0, bottomPad: 0 };
  }
  const safeRow = Math.max(1, rowHeight);
  const safeTop = Math.max(0, scrollTop);
  const safeHeight = Math.max(safeRow, viewportHeight);
  const firstVisible = Math.floor(safeTop / safeRow);
  const visibleCount = Math.ceil(safeHeight / safeRow);
  const start = Math.max(0, firstVisible - overscan);
  const end = Math.min(total, firstVisible + visibleCount + overscan);
  return {
    start,
    end,
    topPad: start * safeRow,
    bottomPad: Math.max(0, (total - end) * safeRow),
  };
}
