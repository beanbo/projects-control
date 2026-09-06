import { describe, expect, it } from 'vitest';
import { count, fmtInt, fmtNum, fmtDuration, pluralWord, NOUNS } from './format';

const NBSP = ' ';
const MINUS = '−';

describe('format.ts', () => {
  it('склонения', () => {
    expect(pluralWord(1, NOUNS.module)).toBe('модуль');
    expect(pluralWord(2, NOUNS.module)).toBe('модуля');
    expect(pluralWord(5, NOUNS.module)).toBe('модулей');
    expect(pluralWord(11, NOUNS.event)).toBe('событий');
    expect(pluralWord(21, NOUNS.failure)).toBe('сбой');
    expect(count(8, NOUNS.module)).toBe(`8${NBSP}модулей`);
  });

  it('числа', () => {
    expect(fmtInt(1234567)).toBe(`1${NBSP}234${NBSP}567`);
    expect(fmtNum(4.5)).toBe('4,5');
    expect(fmtNum(-1234.25, 2)).toBe(`${MINUS}1${NBSP}234,25`);
  });

  it('длительность', () => {
    expect(fmtDuration(240000)).toBe('2д 18ч');
    expect(fmtDuration(3720)).toBe('1ч 2м');
    expect(fmtDuration(null)).toBe('');
  });
});
