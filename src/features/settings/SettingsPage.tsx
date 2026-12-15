import { useEffect, useState, type ReactNode } from 'react';
import { useStore } from '@/app/store';
import type { AgentRow, Settings } from '@/bridge/ipc-types';
import { agentTokenSet, autostartQuery, autostartSet, manifestsRescan, moduleRefresh, pickManifestFile, settingsUpdate, toastExample } from '@/bridge/commands';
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
  const showClaude = useStore((s) => Object.values(s.modules).some((m) => m.manifest.features_declared.includes('tickets')));
  const [autostart, setAutostart] = useState(false);
  const [paths, setPaths] = useState('');
  const [pathsDirty, setPathsDirty] = useState(false);
  const [pathsBusy, setPathsBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);

  useEffect(() => {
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
  const setToast = (k: keyof Settings['toasts'], v: boolean) => patch({ toasts: { [k]: v } });
  const setPoll = (k: keyof Settings['poll'], v: number) => patch({ poll: { [k]: v } });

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
              {Object.values(modules).some((m) => m.status?.procs.some((p) => p.id)) ?
                Object.values(modules).flatMap((m) => (m.status?.procs ?? []).flatMap((p) => {
                  const id = p.id;
                  if (!id) return [];
                  const module = m.id.toLowerCase();
                  const label = `${m.manifest.name} · ${p.name}`;
                  return [<label className="settings__check-rule" key={`${m.id}/${id}`}>
                    <input type="checkbox" checked={t.checks?.[module]?.[id] === true}
                      onChange={(e) => patch({ toasts: { checks: { [module]: { [id]: e.target.checked } } } })} />
                    <span>{label}</span>
                  </label>];
                })) :
                <div className="srow__desc">Агенты ещё не передали проверки для выбора</div>}
            </div>}
            <Toggle on={t.quiet_hours} onChange={(v) => setToast('quiet_hours', v)} label="Тихие часы 23:00–08:00" desc="копятся в центре уведомлений, тосты не показываются" />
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
            <Row label="Тема · язык" desc="тёмная · русский">
              <span className="srow__fixed">фиксировано</span>
            </Row>
          </div>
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
        <AgentsTable agents={agents} onDetach={(a) => void detach(a)} busy={pathsBusy || pathsDirty} />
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

function AgentsTable({ agents, onDetach, busy }: { agents: AgentRow[]; onDetach: (a: AgentRow) => void; busy: boolean }) {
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
        <AgentRowView key={`${a.source}/${a.module_id}/${i}`} a={a} busy={busy} onDetach={() => onDetach(a)} />
      ))}
    </div>
  );
}

const STATE_TEXT: Record<string, string> = { Ok: 'отвечает', Slow: 'медленно', Down: 'не отвечает', Unsupported: 'нет агента' };

function AgentRowView({ a, onDetach, busy }: { a: AgentRow; onDetach: () => void; busy: boolean }) {
  const [token, setToken] = useState('');
  const lintCount = a.contract_lints.reduce((s, l) => s + l.count, 0) + a.manifest_lints.reduce((s, l) => s + l.count, 0);
  const planned = a.kind === 'none' && !a.manifest_error;
  const color = a.manifest_error ? 'var(--err)' : planned ? 'var(--text-4)' : STATE_COLOR[a.state as string] ?? 'var(--idle)';
  return (
    <div className={cx('atable__row', a.manifest_error && 'atable__row--err')}>
      <span className="atable__name">{a.name}</span>
      <span className="atable__via">{a.kind}</span>
      <span className="mono atable__addr">{a.address}</span>
      <span className="atable__state" style={{ color }}>
        <span className="atable__dot" style={{ background: color }} />
        <span className="atable__statetext">
          {a.manifest_error ?? (planned ? 'не опрашивается' : STATE_TEXT[a.state as string] ?? (a.state as string))}
        </span>
      </span>
      <span className="atable__lints">
        {a.compat && (a.compat as { kind?: string }).kind === 'Newer' && <span className="badge badge--warn">агент новее</span>}
        {lintCount > 0 ? `${lintCount} замеч.` : 'замечаний нет'}
      </span>
      <span className="atable__acts">
        {a.needs_token && (
          <span className="atable__token">
            <input className="atable__tokin" type="password" placeholder="токен" value={token} onChange={(e) => setToken(e.target.value)} />
            <button className="linkbtn" onClick={() => { agentTokenSet(a.module_id as string, token).then(() => setToken('')).catch(() => {}); }}>Задать</button>
          </span>
        )}
        {!planned && !a.manifest_error && <button className="linkbtn" onClick={() => moduleRefresh(a.module_id as string)}>Проверить</button>}
        {a.source && <button className="linkbtn" disabled={busy} onClick={onDetach}
          aria-label={`Убрать из пульта · ${a.name}`} title={a.source}>Убрать из пульта</button>}
      </span>
    </div>
  );
}
