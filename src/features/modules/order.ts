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
