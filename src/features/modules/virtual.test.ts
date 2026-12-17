import { describe, expect, it } from 'vitest';
import { computeVirtualWindow, LOG_OVERSCAN, LOG_ROW_HEIGHT } from './virtual';

describe('computeVirtualWindow', () => {
  it('handles empty list', () => {
    expect(computeVirtualWindow(0, 0, 400)).toEqual({ start: 0, end: 0, topPad: 0, bottomPad: 0 });
  });

  it('starts at 0 and computes bottom padding near top', () => {
    const win = computeVirtualWindow(500, 0, 240, 24, 10);
    expect(win.start).toBe(0);
    expect(win.end).toBe(20); // 10 visible + 10 overscan
    expect(win.topPad).toBe(0);
    expect(win.bottomPad).toBe(480 * 24);
  });

  it('computes middle window with symmetric overscan and exact total height', () => {
    const total = 1000;
    const win = computeVirtualWindow(total, 2400, 480, LOG_ROW_HEIGHT, LOG_OVERSCAN);
    expect(win.start).toBe(100 - LOG_OVERSCAN);
    expect(win.end).toBe(120 + LOG_OVERSCAN);
    const renderedHeight = (win.end - win.start) * LOG_ROW_HEIGHT;
    expect(win.topPad + renderedHeight + win.bottomPad).toBe(total * LOG_ROW_HEIGHT);
  });

  it('clamps cleanly at bottom and negative scrollTop', () => {
    const bottom = computeVirtualWindow(200, 100000, 240, 24, 5);
    expect(bottom.end).toBe(200);
    expect(bottom.bottomPad).toBe(0);

    const neg = computeVirtualWindow(200, -500, 240, 24, 5);
    expect(neg.start).toBe(0);
    expect(neg.topPad).toBe(0);
  });
});
