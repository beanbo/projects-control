import { useEffect, useState, type ReactNode } from 'react';
import { useStore } from '@/app/store';
import type { AgentRow, Settings } from '@/bridge/ipc-types';
import { agentTokenDelete, agentTokenSet, autostartQuery, autostartSet, diagnosticsSummary, manifestsRescan, moduleRefresh, openLogsDir, pickManifestFile, settingsUpdate, toastExample, uiViewChanged, updateCheck, updateInstall, updateOpenRelease, type UpdateView } from '@/bridge/commands';
import { statusColor } from '@/features/modules/model';
import { fmtTime } from '@/lib/format';
import { lintDescription } from './lints';
import type { ModuleView } from '@/bridge/ipc-types';
import pkg from '../../../package.json';
import './SettingsPage.css';

const cx = (...c: Array<string | false | null | undefined>) => c.filter(Boolean).join(' ');

/** Строка настройки: слева название и пояснение, справа управление (макет). */
function Row({ label, desc, children }: { label: string; desc?: string; children: ReactNode }) {
  return (
    <div className="srow">
      <div className="srow__text">
        <div className="srow__label">{label}</div>
        {desc && <div className="srow__desc">{desc}</div>}
      </div>
      <div className="srow__ctl">{children}</div>
    </div>
  );
}

function Toggle({ on, onChange, label, desc }: { on: boolean; onChange: (v: boolean) => void; label: string; desc?: string }) {
  return (
    <Row label={label} desc={desc}>
      <button className={cx('sw', on && 'sw--on')} onClick={() => onChange(!on)} role="switch" aria-checked={on} aria-label={label}>
        <span className="sw__knob" />
      </button>
    </Row>
  );
}

const STATE_COLOR: Record<string, string> = { Ok: 'var(--ok)', Slow: 'var(--suspect)', Down: 'var(--err)', Unsupported: 'var(--idle)' };

/** Настройки (спека 3.5): уведомления, опрос, общее, таблица агентов, пути манифестов. */
export function SettingsPage() {
  const settings = useStore((s) => s.settings);
  const agents = useStore((s) => s.agents);
  const modules = useStore((s) => s.modules);
  const update = useStore((s) => s.update);
  const setUpdate = useStore((s) => s.setUpdate);
  const showClaude = useStore((s) => Object.values(s.modules).some((m) => m.manifest.features_declared.includes('tickets')));
  const [autostart, setAutostart] = useState(false);
  const [paths, setPaths] = useState('');
  const [pathsDirty, setPathsDirty] = useState(false);
  const [pathsBusy, setPathsBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [diagCopied, setDiagCopied] = useState(false);

  useEffect(() => {
    void uiViewChanged(null, null, null);
    autostartQuery().then(setAutostart).catch(() => {});
  }, []);
  useEffect(() => {
    if (settings && !pathsDirty) setPaths(settings.manifest_paths.join('\n'));
  }, [settings, pathsDirty]);

  if (!settings) return <section className="page"><div className="page__head"><h1 className="page__title">Настройки</h1></div></section>;

  const rev = settings.rev ?? 0;
  const patch = (p: Record<string, unknown>) => {
    settingsUpdate(p, rev).catch((e: { code?: string; text?: string }) => setNotice(e?.text ?? 'ошибка сохранения'));
  };
  const setToast = (k: keyof Settings['toasts'], v: boolean | number) => patch({ toasts: { [k]: v } });
  const setPoll = (k: keyof Settings['poll'], v: number) => patch({ poll: { [k]: v } });

  const modulesWithChecks = Object.values(modules)
    .filter((m) => !m.manifest.planned && (m.status?.procs ?? []).some((pr) => pr.id))
    .sort((a, b) => a.manifest.name.localeCompare(b.manifest.name, 'ru'));

  const applyChecksPreset = (mode: 'all' | 'problems' | 'none') => {
    const next: Record<string, Record<string, boolean>> = {};
    for (const m of modulesWithChecks) {
      const modKey = (m.id as string).toLowerCase();
      next[modKey] = {};
      for (const pr of m.status?.procs ?? []) {
        if (!pr.id) continue;
        next[modKey][pr.id] = mode === 'all'
          ? true
          : mode === 'problems'
            ? (pr.level === 'err' || pr.level === 'degraded' || pr.level === 'suspect')
            : false;
      }
    }
    patch({ toasts: { checks: next } });
  };

  const setModuleChecks = (modKey: string, ids: string[], on: boolean) => {
    const map: Record<string, boolean> = {};
    for (const id of ids) map[id] = on;
    patch({ toasts: { checks: { [modKey]: map } } });
  };

  const hours = Array.from({ length: 24 }, (_, i) => i);
  const qStart = settings.toasts.quiet_start_hour ?? 23;
  const qEnd = settings.toasts.quiet_end_hour ?? 8;
  const fmtHour = (h: number) => `${String(h).padStart(2, '0')}:00`;

  const changePaths = async (action: () => Promise<string[] | null>) => {
    setPathsBusy(true);
    try {
      const updated = await action();
      if (updated === null) return;
      await settingsUpdate({ manifest_paths: updated }, rev);
      setPathsDirty(false);
      setNotice(null);
    } catch (e) {
      const err = e as { code?: string; text?: string };
      setNotice(err?.text ?? 'ошибка');
      if (err?.code === 'stale') setPathsDirty(false); // перечитать из свежих настроек
    } finally {
      setPathsBusy(false);
    }
  };
  const attach = () => changePaths(async () => {
    const path = await pickManifestFile();
    if (!path) return null;
    if (settings.manifest_paths.some((s) => s.toLowerCase() === path.toLowerCase())) {
      throw { text: 'Этот манифест уже подключён' };
    }
    return [...settings.manifest_paths, path];
  });
  const detach = (a: AgentRow) => changePaths(async () => {
    const sources = new Set([a.source]);
    if (!a.manifest_error) {
      for (const other of agents) {
        if (other.duplicate_of === a.module_id.toLowerCase()) sources.add(other.source);
      }
    }
    return settings.manifest_paths.filter((path) => !sources.has(path));
  });

  const t = settings.toasts;
  const p = settings.poll;

  return (
    <section className="page settings">
      <div className="page__head">
        <div>
          <h1 className="page__title">Настройки</h1>
          <div className="page__sub">Projects control v{pkg.version} · Windows 11 · один оператор</div>
        </div>
        <div className="settings__file mono">%APPDATA%\ProjectsControl\settings.json</div>
      </div>
      {notice && <div className="settings__notice">{notice}</div>}
      <div className="settings__cols">
        <div className="settings__col">
          <div className="card card--rows">
            <div className="card__head">
              <span>Уведомления Windows</span>
              <span className="card__hint">тосты · центр уведомлений</span>
            </div>
            <Toggle on={t.enabled} onChange={(v) => setToast('enabled', v)} label="Показывать уведомления Windows" desc="тосты справа внизу + центр уведомлений Windows" />
            <Toggle on={t.selected_checks_only} onChange={(v) => setToast('selected_checks_only', v)} label="Только выбранные проверки" />
            {!t.selected_checks_only && <>
            <Toggle on={t.err} onChange={(v) => setToast('err', v)} label="Сбой и потеря связи" desc="статус err: процесс упал, связи нет, синк сломан" />
            <Toggle on={t.guard} onChange={(v) => setToast('guard', v)} label="Действия сторожа" desc="перезапуск, петля рестартов, «не умер»" />
            <Toggle on={t.warn} onChange={(v) => setToast('warn', v)} label="Предупреждения" desc="статус warn: лог молчит, off-site бэкап падает, сертификат" />
            <Toggle on={t.biz} onChange={(v) => setToast('biz', v)} label="События проектов" desc="новый заказ, заявка, жалоба, тикет" />
            </>}
            {t.selected_checks_only && <div className="settings__check-rules">
              {modulesWithChecks.length > 0 ? (
                <>
                  <div className="settings__check-presets">
                    <button type="button" className="btn btn--sm" onClick={() => applyChecksPreset('problems')}>Только проблемные</button>
                    <button type="button" className="btn btn--sm" onClick={() => applyChecksPreset('all')}>Выбрать все</button>
                    <button type="button" className="btn btn--sm" onClick={() => applyChecksPreset('none')}>Сбросить</button>
                  </div>
                  {modulesWithChecks.map((m) => {
                    const modKey = (m.id as string).toLowerCase();
                    const procs = (m.status?.procs ?? []).filter((pr): pr is typeof pr & { id: string } => Boolean(pr.id));
                    const selCount = procs.filter((pr) => t.checks?.[modKey]?.[pr.id] === true).length;
                    return (
                      <details key={m.id as string} className="settings__check-group" open={selCount > 0}>
                        <summary className="settings__check-group-head">
                          <span>{m.manifest.name}</span>
                          <span className="settings__check-group-meta">
                            {selCount} / {procs.length}
                          </span>
                        </summary>
                        <div className="settings__check-group-body">
                          <div className="settings__check-group-acts">
                            <button type="button" className="linkbtn" onClick={() => setModuleChecks(modKey, procs.map((pr) => pr.id), true)}>все</button>
                            <button type="button" className="linkbtn" onClick={() => setModuleChecks(modKey, procs.map((pr) => pr.id), false)}>снять</button>
                          </div>
                          {procs.map((pr) => (
                            <label className="settings__check-rule" key={`${m.id}/${pr.id}`}>
                              <input type="checkbox" checked={t.checks?.[modKey]?.[pr.id] === true}
                                onChange={(e) => patch({ toasts: { checks: { [modKey]: { [pr.id]: e.target.checked } } } })} />
                              <span className="settings__check-dot" style={{ background: statusColor(pr.level) }} />
                              <span>{pr.name}</span>
                            </label>
                          ))}
                        </div>
                      </details>
                    );
                  })}
                </>
              ) : (
                <div className="srow__desc">Агенты ещё не передали проверки для выбора</div>
              )}
            </div>}
            <Toggle on={t.quiet_hours} onChange={(v) => setToast('quiet_hours', v)} label={`Тихие часы ${fmtHour(qStart)}–${fmtHour(qEnd)}`} desc="копятся в центре уведомлений, тосты не показываются" />
            {t.quiet_hours && (
              <Row label="Расписание тихих часов" desc="начало и окончание по местному времени">
                <select className="settings__hour" aria-label="Начало тихих часов" value={qStart} onChange={(e) => setToast('quiet_start_hour', Number(e.target.value))}>
                  {hours.map((h) => <option key={h} value={h}>{fmtHour(h)}</option>)}
                </select>
                <span className="srow__fixed">–</span>
                <select className="settings__hour" aria-label="Конец тихих часов" value={qEnd} onChange={(e) => setToast('quiet_end_hour', Number(e.target.value))}>
                  {hours.map((h) => <option key={h} value={h}>{fmtHour(h)}</option>)}
                </select>
              </Row>
            )}
            {t.quiet_hours && <Toggle on={t.quiet_summary} onChange={(v) => setToast('quiet_summary', v)}
              label="Сводка после тихих часов" desc="Одно уведомление по проблемам, которые ещё актуальны" />}
            <Toggle on={t.sound} onChange={(v) => setToast('sound', v)} label="Звук" desc="системный звук уведомления" />
            <div className="srow srow--foot">
              <span className="srow__desc">
                Уведомление открывает модуль на вкладке «События».
              </span>
              <button className="btn" onClick={() => toastExample().catch((e) => setNotice((e as { text?: string })?.text ?? 'ошибка'))}>
                Показать пример
              </button>
            </div>
          </div>
        </div>
        <div className="settings__col">
          <div className="card card--rows">
            <div className="card__head">
              <span>Опрос</span>
              <span className="card__hint">не чаще, чем просит манифест</span>
            </div>
            <Picker label="Состояние процессов" desc="health, порты, процессы" value={p.status_sec} opts={[15, 30, 60]} onChange={(v) => setPoll('status_sec', v)} />
            <Picker label="Логи и события" desc="хвост логов, лента событий" value={p.log_sec} opts={[30, 60, 300]} onChange={(v) => setPoll('log_sec', v)} />
            <Picker label="Счётчики и таблицы" desc="SQL, API клиентов, очереди" value={p.data_sec} opts={[60, 300, 900]} onChange={(v) => setPoll('data_sec', v)} />
          </div>
          <div className="card card--rows">
            <div className="card__head">
              <span>Общее</span>
            </div>
            <Toggle on={autostart} onChange={(v) => { setAutostart(v); autostartSet(v).catch((e) => { setNotice((e as { text?: string })?.text ?? 'ошибка'); setAutostart(!v); }); }} label="Запуск при входе в Windows" desc="задача планировщика ProjectsControl · триггер «вход в систему»" />
            <Toggle on={settings.general.minimize_to_tray} onChange={(v) => patch({ general: { minimize_to_tray: v } })} label="Сворачивать в трей" desc="закрытие окна не останавливает опрос и уведомления" />
            {settings.general.minimize_to_tray && (
              <Toggle on={settings.general.unload_webview_in_tray ?? true} onChange={(v) => patch({ general: { unload_webview_in_tray: v } })} label="Выгружать окно в трее" desc="освобождает ~330 МБ ОЗУ WebView2 через 5 мин простоя и при автозапуске" />
            )}
            <Row label="Тема · язык" desc="тёмная · русский">
              <span className="srow__fixed">фиксировано</span>
            </Row>
            <Row label="Диагностика" desc="журнал работы и санитизированная сводка без секретов">
              <button type="button" className="btn btn--sm" onClick={() => void openLogsDir().catch((e) => setNotice((e as { text?: string })?.text ?? 'не удалось открыть папку логов'))}>
                Папка логов
              </button>
              <button
                type="button"
                className="btn btn--sm"
                onClick={() => {
                  setNotice(null);
                  diagnosticsSummary()
                    .then((text) => navigator.clipboard.writeText(text))
                    .then(() => {
                      setDiagCopied(true);
                      window.setTimeout(() => setDiagCopied(false), 2000);
                    })
                    .catch((e) => setNotice((e as { text?: string })?.text ?? 'не удалось скопировать диагностику'));
                }}
              >
                {diagCopied ? 'Скопировано ✓' : 'Сводка'}
              </button>
            </Row>
          </div>
          <UpdateCard
            autoCheck={settings.general.auto_check_updates ?? true}
            onToggleAuto={(v) => patch({ general: { auto_check_updates: v } })}
            update={update}
            onChecked={(u) => setUpdate(u)}
            onNotice={(msg) => setNotice(msg)}
          />
        </div>
      </div>

      <div className="card card--rows">
        <div className="card__head">
          <span>Агенты и пути подключения</span>
          <div className="settings__manifest-actions">
            <button className="linkbtn" onClick={() => manifestsRescan()}>Перечитать манифесты</button>
            <button className="btn btn--primary" disabled={pathsBusy || pathsDirty} onClick={() => void attach()}>Подключить модуль</button>
          </div>
        </div>
        <AgentsTable agents={agents} modules={modules} onDetach={(a) => void detach(a)} onNotice={setNotice} busy={pathsBusy || pathsDirty} />
      </div>

      {showClaude && <ClaudeSettings tickets={(settings.features?.tickets ?? {}) as ClaudeCfg} onSave={(k, v) => patch({ features: { tickets: { [k]: v } } })} />}

      <details className="card card--rows">
        <summary className="card__head">
          <span>Пути манифестов</span>
          <span className="card__hint">по одному пути в строке</span>
        </summary>
        <div className="settings__body">
          <textarea className="settings__paths" value={paths} onChange={(e) => { setPaths(e.target.value); setPathsDirty(true); }} rows={Math.max(3, paths.split('\n').length)} spellCheck={false} />
          <div className="settings__paths-actions">
            <button className="btn btn--primary" disabled={!pathsDirty || pathsBusy}
              onClick={() => void changePaths(async () => paths.split('\n').map((s) => s.trim()).filter(Boolean))}>Сохранить</button>
            {pathsDirty && <button className="btn" onClick={() => { setPaths(settings.manifest_paths.join('\n')); setPathsDirty(false); }}>Отмена</button>}
          </div>
        </div>
      </details>
    </section>
  );
}

interface ClaudeCfg {
  claude_shortcut?: string;
  claude_cli?: string;
  claude_process?: string;
  claude_window_title?: string;
}

/** Настройки Claude для фичи тикетов (§3.14): ярлык GUI, CLI, процесс и заголовок окна. */
function ClaudeSettings({ tickets, onSave }: { tickets: ClaudeCfg; onSave: (key: keyof ClaudeCfg, value: string) => void }) {
  return (
    <div className="card card--rows">
      <div className="card__head">
        <span>Claude</span>
        <span className="card__hint">вкладка «Тикеты»</span>
      </div>
      <div className="settings__hint">Режим GUI поднимает окно Claude Desktop и вставляет промпт из буфера. Режим claude -p запускает CLI в каталоге репозитория.</div>
      <TextField label="Ярлык Claude Desktop (.lnk/.exe)" value={tickets.claude_shortcut ?? ''} placeholder="C:\\Users\\…\\Claude.lnk" onSave={(v) => onSave('claude_shortcut', v)} />
      <TextField label="Путь к claude CLI" value={tickets.claude_cli ?? ''} placeholder="claude (или полный путь)" onSave={(v) => onSave('claude_cli', v)} />
      <TextField label="Имя процесса окна" value={tickets.claude_process ?? ''} placeholder="claude.exe" onSave={(v) => onSave('claude_process', v)} />
      <TextField label="Заголовок окна содержит" value={tickets.claude_window_title ?? ''} placeholder="Claude" onSave={(v) => onSave('claude_window_title', v)} />
    </div>
  );
}

function TextField({ label, value, placeholder, onSave }: { label: string; value: string; placeholder?: string; onSave: (v: string) => void }) {
  const [v, setV] = useState(value);
  useEffect(() => setV(value), [value]);
  const commit = () => {
    if (v !== value) onSave(v.trim());
  };
  return (
    <label className="tfield">
      <span className="tfield__label">{label}</span>
      <input
        className="tfield__in mono"
        value={v}
        placeholder={placeholder}
        spellCheck={false}
        onChange={(e) => setV(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === 'Enter') (e.target as HTMLInputElement).blur();
        }}
      />
    </label>
  );
}

function Picker({ label, desc, value, opts, onChange }: { label: string; desc?: string; value: number; opts: number[]; onChange: (v: number) => void }) {
  return (
    <Row label={label} desc={desc}>
      <div className="picker__opts">
        {opts.map((o) => (
          <button key={o} className={cx('picker__opt', value === o && 'picker__opt--on')} onClick={() => onChange(o)}>
            {o >= 60 ? `${o / 60} мин` : `${o} с`}
          </button>
        ))}
      </div>
    </Row>
  );
}

function AgentsTable({
  agents,
  modules,
  onDetach,
  onNotice,
  busy,
}: {
  agents: AgentRow[];
  modules: Record<string, ModuleView>;
  onDetach: (a: AgentRow) => void;
  onNotice: (msg: string | null) => void;
  busy: boolean;
}) {
  return (
    <div className="atable">
      <div className="atable__head">
        <span>Модуль</span>
        <span>Способ</span>
        <span>Адрес</span>
        <span>Состояние</span>
        <span>Контракт</span>
        <span />
      </div>
      {agents.map((a, i) => (
        <AgentRowView
          key={`${a.source}/${a.module_id}/${i}`}
          a={a}
          live={modules[a.module_id as string]}
          busy={busy}
          onDetach={() => onDetach(a)}
          onNotice={onNotice}
        />
      ))}
    </div>
  );
}

const STATE_TEXT: Record<string, string> = { Ok: 'отвечает', Slow: 'медленно', Down: 'не отвечает', Unsupported: 'нет агента' };

function AgentRowView({
  a,
  live,
  onDetach,
  onNotice,
  busy,
}: {
  a: AgentRow;
  live?: ModuleView;
  onDetach: () => void;
  onNotice: (msg: string | null) => void;
  busy: boolean;
}) {
  const [token, setToken] = useState('');
  const [tokSaved, setTokSaved] = useState(false);
  const [open, setOpen] = useState(false);

  const liveTr = live?.transport;
  const contractLints = liveTr?.lints?.length ? liveTr.lints : a.contract_lints;
  const manifestLints = a.manifest_lints;
  const compat = liveTr?.compat ?? a.compat;
  const state = (liveTr?.state ?? a.state) as string;
  const lintCount = contractLints.reduce((s, l) => s + l.count, 0) + manifestLints.reduce((s, l) => s + l.count, 0);
  const planned = a.kind === 'none' && !a.manifest_error;
  const color = a.manifest_error ? 'var(--err)' : planned ? 'var(--text-4)' : STATE_COLOR[state] ?? 'var(--idle)';

  const saveToken = () => {
    onNotice(null);
    agentTokenSet(a.module_id as string, token)
      .then(() => {
        setToken('');
        setTokSaved(true);
        window.setTimeout(() => setTokSaved(false), 2000);
      })
      .catch((e) => onNotice((e as { text?: string })?.text ?? `Не удалось сохранить токен для ${a.name}`));
  };
  const removeToken = () => {
    onNotice(null);
    agentTokenDelete(a.module_id as string).catch((e) =>
      onNotice((e as { text?: string })?.text ?? `Не удалось удалить токен для ${a.name}`),
    );
  };

  return (
    <div className="atable__entry">
      <div className={cx('atable__row', a.manifest_error && 'atable__row--err')}>
        <button type="button" className="atable__expand" onClick={() => setOpen((v) => !v)} aria-expanded={open} title="Показать подробности агента и контракта">
          <span className="atable__caret">{open ? '▾' : '▸'}</span>
          <span className="atable__name">{a.name}</span>
        </button>
        <span className="atable__via">{a.kind}</span>
        <span className="mono atable__addr" title={a.address}>{a.address}</span>
        <span className="atable__state" style={{ color }}>
          <span className="atable__dot" style={{ background: color }} />
          <span className="atable__statetext" title={a.manifest_error ?? liveTr?.last_error ?? undefined}>
            {a.manifest_error ?? (planned ? 'не опрашивается' : STATE_TEXT[state] ?? state)}
          </span>
        </span>
        <span className="atable__lints">
          {compat && (compat as { kind?: string }).kind === 'newer' && <span className="badge badge--warn">агент новее</span>}
          <button type="button" className={cx('linkbtn', lintCount > 0 && 'atable__lints-btn--warn')} onClick={() => setOpen((v) => !v)}>
            {lintCount > 0 ? `${lintCount} замеч.` : 'замечаний нет'}
          </button>
        </span>
        <span className="atable__acts">
          {!planned && !a.manifest_error && <button className="linkbtn" onClick={() => moduleRefresh(a.module_id as string)}>Проверить</button>}
          {a.source && <button className="linkbtn" disabled={busy} onClick={onDetach}
            aria-label={`Убрать из пульта · ${a.name}`} title={a.source}>Убрать из пульта</button>}
        </span>
      </div>
      {open && (
        <div className="ainsp">
          <div className="ainsp__meta">
            <span>id: <code className="mono">{a.module_id as string}</code></span>
            {liveTr?.latency_ms != null && <span>ответ: <code className="mono">{liveTr.latency_ms} мс</code></span>}
            {liveTr?.last_ok && <span>последний ok: <code className="mono">{fmtTime(liveTr.last_ok)}</code></span>}
            {liveTr && liveTr.restarts > 0 && <span>перезапусков актора: <code className="mono">{liveTr.restarts}</code></span>}
            {liveTr?.last_error && <span className="ainsp__err">ошибка: {liveTr.last_error}</span>}
          </div>
          {a.needs_token && (
            <div className="ainsp__token">
              <span className={cx('ainsp__tokstatus', a.token_set ? 'ainsp__tokstatus--ok' : 'ainsp__tokstatus--miss')}>
                {a.token_set ? 'Токен задан в Credential Manager' : 'Токен не задан (агент требует X-PC-Token)'}
              </span>
              <span className="atable__token">
                <input
                  className="atable__tokin"
                  type="password"
                  placeholder={a.token_set ? 'новый токен' : 'токен'}
                  value={token}
                  onChange={(e) => setToken(e.target.value)}
                />
                <button type="button" className="linkbtn" onClick={saveToken}>{tokSaved ? 'Сохранён ✓' : a.token_set ? 'Заменить' : 'Задать'}</button>
                {a.token_set && (
                  <button type="button" className="linkbtn ainsp__del" onClick={removeToken}>Удалить</button>
                )}
              </span>
            </div>
          )}
          {(manifestLints.length > 0 || contractLints.length > 0) && (
            <div className="ainsp__block">
              <div className="ainsp__title">Замечания контракта и манифеста</div>
              <ul className="ainsp__lints">
                {manifestLints.map((l) => (
                  <li key={`m:${l.code}`}>
                    <code className="mono ainsp__code">{l.code}</code>
                    <span className="ainsp__cnt">×{l.count}</span>
                    <span className="ainsp__desc">{lintDescription(l.code)} (манифест)</span>
                  </li>
                ))}
                {contractLints.map((l) => (
                  <li key={`c:${l.code}`}>
                    <code className="mono ainsp__code">{l.code}</code>
                    <span className="ainsp__cnt">×{l.count}</span>
                    <span className="ainsp__desc">{lintDescription(l.code)}</span>
                  </li>
                ))}
              </ul>
            </div>
          )}
          <div className="ainsp__block">
            <div className="ainsp__title">Пути</div>
            <div className="ainsp__paths mono">
              <div>манифест: {a.source}</div>
              {a.resolved.map((p, idx) => (
                <div key={idx}>{p}</div>
              ))}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

function fmtMb(bytes: number | null | undefined): string {
  if (!bytes || bytes <= 0) return '';
  return `${(bytes / (1024 * 1024)).toFixed(1)} МБ`;
}

function UpdateCard({
  autoCheck,
  onToggleAuto,
  update,
  onChecked,
  onNotice,
}: {
  autoCheck: boolean;
  onToggleAuto: (v: boolean) => void;
  update: UpdateView | null;
  onChecked: (u: UpdateView) => void;
  onNotice: (msg: string) => void;
}) {
  const phase = update?.phase ?? 'idle';
  const busy = phase === 'checking' || phase === 'downloading' || phase === 'verifying' || phase === 'installing';
  const latest = update?.latest_version ?? null;
  const pct = update && update.total_bytes > 0
    ? Math.min(100, Math.round((update.downloaded_bytes / update.total_bytes) * 100))
    : 0;

  let statusText = 'Нажмите «Проверить сейчас», чтобы свериться с GitHub Releases.';
  let statusCls = '';
  if (phase === 'checking') {
    statusText = 'Проверяю наличие обновлений на GitHub…';
    statusCls = 'upd__status--info';
  } else if (phase === 'downloading') {
    const prog = update && update.total_bytes > 0
      ? `${fmtMb(update.downloaded_bytes)} / ${fmtMb(update.total_bytes)} (${pct}%)`
      : fmtMb(update?.downloaded_bytes);
    statusText = `Скачиваю v${latest} и проверяю SHA-256… ${prog}`.trim();
    statusCls = 'upd__status--info';
  } else if (phase === 'verifying') {
    statusText = 'Проверяю контрольную сумму SHA-256…';
    statusCls = 'upd__status--info';
  } else if (phase === 'installing') {
    statusText = `Устанавливаю v${latest} — приложение обновится и перезапустится…`;
    statusCls = 'upd__status--info';
  } else if (phase === 'available' && latest) {
    const size = fmtMb(update?.asset_bytes);
    statusText = `Доступна новая версия v${latest}${size ? ` (${size})` : ''}`;
    statusCls = 'upd__status--ok';
  } else if (phase === 'latest') {
    statusText = `Установлена актуальная версия v${update?.current_version ?? pkg.version}`;
    statusCls = 'upd__status--ok';
  } else if (phase === 'error' && update?.error) {
    statusText = update.error;
    statusCls = 'upd__status--err';
  }

  const doCheck = () => {
    updateCheck()
      .then((u) => onChecked(u))
      .catch((e: { text?: string }) => onNotice(e?.text ?? 'Не удалось проверить обновления'));
  };

  const doInstall = () => {
    if (update && !update.can_install) {
      updateOpenRelease().catch((e: { text?: string }) => onNotice(e?.text ?? 'Не удалось открыть браузер'));
      return;
    }
    updateInstall().catch((e: { text?: string }) => onNotice(e?.text ?? 'Не удалось запустить установку'));
  };

  return (
    <div className="card card--rows">
      <div className="card__head">
        <span>Обновления</span>
        <span className="card__hint">GitHub Releases · v{pkg.version}</span>
      </div>
      <Toggle
        on={autoCheck}
        onChange={onToggleAuto}
        label="Проверять обновления автоматически"
        desc="раз в сутки через GitHub Releases, без телеметрии; проверка SHA-256 перед установкой"
      />
      <div className="upd__box">
        <div className={cx('upd__status', statusCls)}>{statusText}</div>
        {update?.error && phase !== 'error' && (
          <div className="upd__status upd__status--err">{update.error}</div>
        )}
        {phase === 'downloading' && update && update.total_bytes > 0 && (
          <div className="upd__bar">
            <div className="upd__bar-fill" style={{ width: `${pct}%` }} />
          </div>
        )}
        {update?.last_checked_at && (
          <div className="upd__meta">Последняя проверка: {update.last_checked_at}</div>
        )}
        {latest && update?.notes && (
          <div className="upd__notes sel">{update.notes}</div>
        )}
        <div className="upd__actions">
          <button type="button" className="btn" disabled={busy} onClick={doCheck}>
            {phase === 'checking' ? 'Проверяю…' : 'Проверить сейчас'}
          </button>
          {latest && (
            <button type="button" className="btn btn--primary" disabled={busy} onClick={doInstall}>
              {update?.can_install ? `Установить v${latest}` : `Скачать v${latest}`}
            </button>
          )}
          <button
            type="button"
            className="btn"
            onClick={() => updateOpenRelease().catch((e: { text?: string }) => onNotice(e?.text ?? 'Не удалось открыть GitHub'))}
          >
            Открыть GitHub
          </button>
        </div>
      </div>
    </div>
  );
}
