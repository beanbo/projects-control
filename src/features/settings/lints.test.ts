import { describe, expect, it } from 'vitest';
import { KNOWN_LINT_CODES, lintDescription } from './lints';

describe('lintDescription', () => {
  it('returns specific Russian explanation for every known lint code', () => {
    expect(KNOWN_LINT_CODES.length).toBeGreaterThanOrEqual(40);
    for (const code of KNOWN_LINT_CODES) {
      const desc = lintDescription(code);
      expect(desc.length).toBeGreaterThan(5);
      expect(desc).not.toBe('Отклонение от контракта агента');
    }
  });

  it('falls back cleanly for unknown lint code', () => {
    expect(lintDescription('some_future_code')).toBe('Отклонение от контракта агента');
  });
});
