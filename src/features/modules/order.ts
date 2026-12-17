/** Единственная реализация правила сортировки плиток (спека §2, §4.1, §5.5): rank asc, attn desc, name asc. */
import type { ModuleView } from '@/bridge/ipc-types';
import { NO_DATA_RANK, PLANNED_RANK, SEVERITY } from './model';

export function rankOf(m: ModuleView): number {
  if (m.manifest.planned) return PLANNED_RANK; // список дел — всегда хвостом
  return m.status ? SEVERITY[m.status.status] : NO_DATA_RANK;
}

const collator = new Intl.Collator('ru');

/** Порядок id по правилу спеки. Стабилен: одинаковый набор + ключи → тот же порядок. */
export function computeOrder(modules: Record<string, ModuleView>): string[] {
  return Object.values(modules)
    .slice()
    .sort((a, b) => rankOf(a) - rankOf(b) || b.attn.count - a.attn.count || collator.compare(a.manifest.name, b.manifest.name))
    .map((m) => m.id as string);
}

/** Тот же массив-ссылка, если порядок не изменился (ноль реконсиляции, §4.1). */
export function reorder(prev: string[], modules: Record<string, ModuleView>): string[] {
  const next = computeOrder(modules);
  if (prev.length === next.length && prev.every((id, i) => id === next[i])) return prev;
  return next;
}

/**
 * Отложенная пересортировка при наведении курсора на сетку Обзора (§4.1):
 * пока курсор над сеткой, существующие плитки не прыгают под мышью; удалённые
 * убираются, новые дописываются в хвост. При уходе курсора порядок сразу выравнивается.
 */
export function reconcileHoverOrder(displayed: string[], latest: string[], hovered: boolean): string[] {
  if (!hovered || displayed.length === 0) return latest;
  const latestSet = new Set(latest);
  const kept = displayed.filter((id) => latestSet.has(id));
  const keptSet = new Set(kept);
  const added = latest.filter((id) => !keptSet.has(id));
  const merged = added.length > 0 ? [...kept, ...added] : kept;
  if (merged.length === displayed.length && merged.every((id, i) => id === displayed[i])) return displayed;
  return merged;
}
