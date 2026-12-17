/** Человекочитаемые пояснения кодов замечаний контракта и манифеста (integration/CONTRACT.md §11). */

const LINT_DESCRIPTIONS: Record<string, string> = {
  // Манифест
  poll_clamped: 'Интервал опроса меньше 5 с — поднят до 5 с',
  log_name_invalid: 'Недопустимое имя лога — запись отброшена',
  log_path_invalid: 'Путь лога не абсолютный или содержит «..» — отброшен',
  path_remote: 'Путь лога на сетевом диске — читается с дедлайном',
  log_encoding_unknown: 'Неизвестная кодировка лога в манифесте',
  tickets_invalid: 'Некорректный блок tickets — вкладка тикетов отключена',
  feature_path_missing: 'Не найден каталог, указанный в блоке фичи манифеста',
  // Статус
  status_unknown: 'Поле status вне набора err/degraded/suspect/ok/idle',
  status_text_missing: 'Отсутствует status_text — подставлен текст по умолчанию',
  status_text_long: 'status_text длиннее трёх слов',
  ts_invalid: 'Некорректная метка времени (ожидается RFC 3339 со смещением)',
  health_invalid: 'health_24h не равен 24 символам из набора g/o/y/r/.',
  guard_placeholder: 'Заглушка (прочерк) вместо null в guard',
  proc_invalid: 'Некорректный элемент в массиве procs',
  proc_level_unknown: 'Неизвестный уровень procs[].level',
  proc_id_invalid: 'Невалидный или дублирующийся procs[].id',
  proc_checked_at_invalid: 'Некорректная метка procs[].checked_at (ожидается RFC 3339)',
  proc_fresh_for_invalid: 'procs[].fresh_for_sec должен быть положительным целым числом',
  last_restart_no_ts: 'В last_restart отсутствует обязательное поле ts',
  number_expected: 'Ожидалось числовое значение',
  number_placeholder: 'Передан прочерк/заглушка вместо числа — лучше опускать поле',
  // События
  event_ts_invalid: 'Некорректная метка времени события',
  event_level_unknown: 'Неизвестный уровень события (ожидается ok/warn/err)',
  event_kind_unknown: 'Неизвестный вид события (ожидается guard/err/biz/sys)',
  event_text_missing: 'Событие без текста отброшено',
  dedupe_reserved: 'Ключ dedupe с префиксом «pc:» зарезервирован пультом',
  // Переменные
  var_name_missing: 'Переменная без имени отброшена',
  var_apply_unknown: 'Неизвестный режим применения var.apply',
  var_type_unknown: 'Неизвестный тип переменной var.type',
  applied_unknown: 'Ответ PUT /vars содержит неизвестное значение applied',
  // Действия и задания
  action_label_missing: 'Действие без подписи label',
  action_kind_unknown: 'Неизвестный kind действия (ожидается primary/default/danger)',
  action_id_non_ascii: 'id действия содержит не-латинские символы (рекомендуется [a-z0-9_-])',
  confirm_missing: 'Для primary/danger-действия не указан текст подтверждения confirm',
  job_state_unknown: 'Неизвестное состояние job (ожидается running/done/failed)',
  // Данные
  counter_invalid: 'Некорректный элемент в data.counters',
  counter_level_unknown: 'Неизвестный уровень в counters[].level',
  cell_level_unknown: 'Неизвестный уровень в ячейке таблицы',
  row_invalid: 'Некорректная строка в data.table.rows',
  table_truncated: 'В таблице больше 50 строк — лишние строки отброшены',
  table_width_invalid: 'Некорректная ширина столбца в data.table.widths',
  // Логи
  log_meta_invalid: 'Некорректные метаданные ответа /log',
  log_text_missing: 'Отсутствует поле text в ответе /log',
  // Общее
  text_truncated: 'Строка превысила лимит контракта и была обрезана',
  bool_expected: 'Ожидалось логическое значение (true/false)',
};

export function lintDescription(code: string): string {
  return LINT_DESCRIPTIONS[code] ?? 'Отклонение от контракта агента';
}

export const KNOWN_LINT_CODES = Object.keys(LINT_DESCRIPTIONS);
