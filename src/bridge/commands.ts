/** Типизированные обёртки над командами Tauri (приложение B). */
import { invoke, isTauri } from '@tauri-apps/api/core';
import type { JobRef, LogTailView, PutOutcome, Settings } from './ipc-types';

/** Ошибка команды ядра: { code, text }. */
export interface CommandError {
  code: string;
  text: string;
}

async function call(cmd: string, args?: Record<string, unknown>): Promise<void> {
  if (!isTauri()) return;
  await invoke(cmd, args).catch((e) => console.error(cmd, e));
}

/** Команда с результатом; отклоняется с CommandError. */
async function callR<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri()) throw { code: 'unsupported', text: 'нет Tauri' } as CommandError;
  return invoke<T>(cmd, args);
}

export const uiViewChanged = (moduleId: string | null, tab: string | null, logFile: string | null) =>
  call('ui_view_changed', { moduleId, tab, logFile });

export const manifestsRescan = () => call('manifests_rescan');

export const moduleRefresh = (moduleId: string, section?: string) => call('module_refresh', { moduleId, section: section ?? null });

export const refreshAll = () => call('refresh_all');

export const notifMarkRead = (moduleIds: string[] | null) => call('notif_mark_read', { moduleIds });

export const uiIntentAck = (token: number) => call('ui_intent_ack', { token });

export const appQuit = () => call('app_quit');

export type GameModeKind = 'standard' | 'plus';
export type GameTarget = { name: string; category?: string; state: string; detail: string | null };
export type GameStepTiming = { step: string; ms: number; ok: boolean; error: string | null };
export interface GameView {
  phase: 'off' | 'enabling' | 'on' | 'restoring' | 'needs_restore';
  mode: GameModeKind | null;
  has_standard?: boolean;
  has_plus?: boolean;
  vm: GameTarget | null;
  service: GameTarget | null;
  targets: GameTarget[];
  steps?: GameStepTiming[];
  error: string | null;
}
export const gameModeView = () => callR<GameView | null>('game_mode_view');
export const gameModeToggle = (mode?: GameModeKind) => call('game_mode_toggle', { mode: mode ?? null });
export const gameModePreview = (mode: GameModeKind) => callR<GameTarget[]>('game_mode_preview', { mode });
export const gameModeDismiss = () => call('game_mode_dismiss');
export const gameModeOpenConfig = (mode: GameModeKind) => callR<void>('game_mode_open_config', { mode });

export type UpdatePhase =
  | 'idle'
  | 'checking'
  | 'latest'
  | 'available'
  | 'downloading'
  | 'verifying'
  | 'installing'
  | 'error';

export interface UpdateView {
  phase: UpdatePhase;
  current_version: string;
  latest_version: string | null;
  release_url: string;
  asset_name: string | null;
  asset_bytes: number | null;
  notes: string;
  can_install: boolean;
  last_checked_at: string | null;
  error: string | null;
  downloaded_bytes: number;
  total_bytes: number;
}

export const updateStatus = () => callR<UpdateView>('update_status');
export const updateCheck = () => callR<UpdateView>('update_check');
export const updateInstall = () => callR<void>('update_install');
export const updateOpenRelease = () => callR<void>('update_open_release');

export const settingsUpdate = (patch: Record<string, unknown>, base: number) => callR<Settings>('settings_update', { patch, base });

export const agentTokenSet = (moduleId: string, token: string) => callR<void>('agent_token_set', { moduleId, token });

export const agentTokenDelete = (moduleId: string) => callR<void>('agent_token_delete', { moduleId });

export const openLogsDir = () => callR<void>('open_logs_dir');

export const diagnosticsSummary = () => callR<string>('diagnostics_summary');

export const autostartQuery = () => callR<boolean>('autostart_query');

export const autostartSet = (enabled: boolean) => callR<void>('autostart_set', { enabled });

export const toastExample = () => callR<void>('toast_example');

export const pickManifestFile = () => callR<string | null>('plugin:dialog|open', {
  options: { title: 'Подключить модуль', multiple: false, directory: false,
    filters: [{ name: 'Манифест Projects control', extensions: ['json'] }] },
});

// --- тикеты (шаг 5) ---
export interface Preset { id: string; label: string; result: string; text: string }
export interface Prompts { prompts: Preset[]; skills: string[] }

export interface TicketRow { id: string; summary: string; category: string; status: string; local: string; handler: string; updated: string }
export interface TicketLink { kind: string; label: string; rel: string | null; attachment_index?: number | null }
export interface TicketFull {
  ticket: { id: string; summary: string; status: string; handler: string; reporter: string; category: string; priority: string; severity: string; submitted: string; updated: string; description: string; bugnotes: string[]; attachments: string[]; source_host: string | null };
  local: { state: string; branch: string; runs: Array<{ ts: string; mode: string; label: string; note: string; matched_process: string | null; state: string | null }> };
  links: TicketLink[];
  cli: { state: string; output_tail: string } | null;
}

export const ticketsList = (moduleId: string) => callR<TicketRow[]>('tickets_list', { moduleId });
export const ticketsGet = (moduleId: string, id: string) => callR<TicketFull>('tickets_get', { moduleId, id });
export const ticketsSetLocal = (moduleId: string, id: string, patch: Record<string, unknown>) => callR<void>('tickets_set_local', { moduleId, id, patch });
export const ticketsPrompts = (moduleId: string) => callR<Prompts>('tickets_prompts', { moduleId });
export const ticketsPromptPreview = (moduleId: string, id: string, preset: string | null, free: string) => callR<string>('tickets_prompt_preview', { moduleId, id, preset, free });
export const ticketsImportHtml = (moduleId: string, path: string | null, text: string | null) => callR<TicketRow>('tickets_import_html', { moduleId, path, text });
export const ticketsHandoffGui = (moduleId: string, id: string, label: string, prompt: string) => callR<{ focused: boolean; launched: boolean; matched_process: string | null }>('tickets_handoff_gui', { moduleId, id, label, prompt });
export const ticketsRunCli = (moduleId: string, id: string, label: string, preset: string | null, free: string, fullAccess: boolean) => callR<{ id: string; state: string }>('tickets_run_cli', { moduleId, id, label, preset, free, fullAccess });
export const ticketsCancelCli = (moduleId: string, id: string) => callR<void>('tickets_cancel_cli', { moduleId, id });
export const ticketsOpenPath = (moduleId: string, rel: string) => callR<void>('tickets_open_path', { moduleId, rel });
export const ticketsOpenAttachment = (moduleId: string, id: string, index: number) => callR<void>('tickets_open_attachment', { moduleId, id, index });

/** Выбор файла через плагин dialog (без JS-обёртки: вызов команды плагина напрямую). */
export async function pickHtmlFile(): Promise<string | null> {
  if (!isTauri()) return null;
  const res = await invoke<string | string[] | null>('plugin:dialog|open', {
    options: { multiple: false, directory: false, filters: [{ name: 'HTML', extensions: ['html', 'htm'] }] },
  });
  return Array.isArray(res) ? res[0] ?? null : res;
}

export const logTail = (moduleId: string, file: string, before?: number) => callR<LogTailView>('log_tail', { moduleId, file, before: before ?? null });

export const logOpenInExplorer = (moduleId: string, file: string) => callR<void>('log_open_in_explorer', { moduleId, file });

export const actionRun = (moduleId: string, actionId: string, confirmed: boolean) => callR<JobRef>('action_run', { moduleId, actionId, confirmed });

export const editsApplyRestart = (moduleId: string, confirmed: boolean) => callR<JobRef>('edits_apply_restart', { moduleId, confirmed });

export const editsApplyReload = (moduleId: string, confirmed: boolean) => callR<JobRef>('edits_apply_reload', { moduleId, confirmed });

export const varPut = (moduleId: string, name: string, value: string) => callR<PutOutcome>('var_put', { moduleId, name, value });

export const varReveal = (moduleId: string, name: string) => callR<{ value: string }>('var_reveal', { moduleId, name });

export const varCopy = (moduleId: string, name: string) => callR<void>('var_copy', { moduleId, name });

export const editsDiscard = (moduleId: string) => callR<void>('edits_discard', { moduleId });
