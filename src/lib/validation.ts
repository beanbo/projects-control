/** Валидация значения переменной по `type` (§4.6). Те же правила, что в `pc_contract::validate`; общий файл кейсов. */

export function enumOptions(vtype: string): string[] | null {
  const t = vtype.trim();
  if (!t.startsWith('enum:')) return null;
  const opts = t.slice(5).split('|').map((s) => s.trim()).filter(Boolean);
  return opts.length > 0 ? opts : null;
}

export function validateVar(vtype: string, value: string): string | null {
  const v = value.trim();
  if (v === '') return 'пустое значение';
  const opts = enumOptions(vtype);
  if (opts) {
    return opts.includes(v) ? null : `одно из: ${opts.join(', ')}`;
  }
  const t = vtype.trim();
  if (t.startsWith('enum:')) {
    return 'одно из: ';
  }
  switch (t) {
    case 'int':
      return /^-?\d+$/.test(v) && Number.isSafeInteger(Number(v)) ? null : 'ожидается целое число';
    case 'bool':
      return v === 'true' || v === 'false' ? null : 'ожидается true / false';
    case 'url':
      return /^https?:\/\/\S+$/.test(v) ? null : 'ожидается https://…';
    case 'chat_id':
      return /^-?\d{1,20}$/.test(v) ? null : 'ожидается id чата (число)';
    case 'path':
      return /[\0\n\r]/.test(v) ? 'ожидается путь' : null;
    default:
      return null;
  }
}
