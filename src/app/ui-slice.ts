/** Типы маршрутизации (state-based, §4.4). */
export type ModuleTab = 'state' | 'vars' | 'events' | 'tickets';
export type Route = { kind: 'overview' } | { kind: 'module'; id: string; tab: ModuleTab } | { kind: 'settings' };
