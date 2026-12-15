import { describe, expect, it } from 'vitest';
import { enumOptions, validateVar } from './validation';

describe('validation.ts', () => {
  it('разбирает варианты enum', () => {
    expect(enumOptions('enum:Авто|Основной|Резерв')).toEqual(['Авто', 'Основной', 'Резерв']);
    expect(enumOptions('enum: a | b ')).toEqual(['a', 'b']);
    expect(enumOptions('enum:')).toBeNull();
    expect(enumOptions('string')).toBeNull();
  });

  it('валидирует значения enum', () => {
    expect(validateVar('enum:Авто|Основной|Резерв', 'Авто')).toBeNull();
    expect(validateVar('enum:Авто|Основной|Резерв', 'Другой')).toContain('одно из:');
  });
});
