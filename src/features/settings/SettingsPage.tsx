import { useEffect, useState } from 'react';
import { useStore } from '@/app/store';
import type { AgentRow, Settings } from '@/bridge/ipc-types';
import { agentTokenSet, autostartQuery, autostartSet, manifestsRescan, moduleRefresh, settingsUpdate, toastExample } from '@/bridge/commands';
import './SettingsPage.css';

const cx = (...c: Array<string | false | null | undefined>) => c.filter(Boolean).join(' ');

function Toggle({ on, onChange, label }: { on: boolean; onChange: (v: boolean) => void; label: string }) {
  return (
    <button className={cx('toggle', on && 'toggle--on')} onClick={() => onChange(!on)} role="switch" aria-checked={on}>
      <span className="toggle__knob" />
      <span className="toggle__label">{label}</span>
    </button>
  );
}

const STATE_COLOR: Record<string, string> = { Ok: 'var(--ok)', Slow: 'var(--suspect)', Down: 'var(--err)', Unsupported: 'var(--idle)' };

/** Настройки (спека 3.5): уведомления, опрос, общее, таблица агентов, пути манифестов. */
export function SettingsPage() {
  const settings = useStore((s) => s.settings);
  const agents = useStore((s) => s.agents);
  const showClaude = useStore((s) => Object.values(s.modules).some((m) => m.manifest.features_declared.includes('tickets')));
  const [autostart, setAutostart] = useState(false);
  const [paths, setPaths] = useState('');
  const [pathsDirty, setPathsDirty] = useState(false);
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

  const savePaths = async () => {
    try {
      await settingsUpdate({ manifest_paths: paths.split('\n').map((s) => s.trim()).filter(Boolean) }, rev);
      setPathsDirty(false);
      setNotice(null);
    } catch (e) {
      const err = e as { code?: string; text?: string };
      setNotice(err?.text ?? 'ошибка');
      if (err?.code === 'stale') setPathsDirty(false); // перечитать из свежих настроек
    }
  };

  const t = settings.toasts;
  const p = settings.poll;

  return (
    <section className="page settings">
      <div className="page__head">
        <h1 className="page__title">Настройки</h1>
      </div>
      {notice && <div className="settings__notice">{notice}</div>}
      <div className="settings__cols">
        <div className="settings__col">
          <div className="card">
            <div className="card__title">Уведомления Windows</div>
            <Toggle on={t.enabled} onChange={(v) => setToast('enabled', v)} label="Показывать тосты" />
            <Toggle on={t.err} onChange={(v) => setToast('err', v)} label="Сбой и потеря связи" />
            <Toggle on={t.guard} onChange={(v) => setToast('guard', v)} label="Действия сторожа" />
            <Toggle on={t.warn} onChange={(v) => setToast('warn', v)} label="Предупреждения" />
            <Toggle on={t.biz} onChange={(v) => setToast('biz', v)} label="События проектов" />
            <Toggle on={t.quiet_hours} onChange={(v) => setToast('quiet_hours', v)} label="Тихие часы 23:00–08:00" />
            <Toggle on={t.sound} onChange={(v) => setToast('sound', v)} label="Звук" />
            <div className="settings__hint">Тост — только на новое событие или смену статуса, не при запуске.</div>
            <button className="btn" onClick={() => toastExample().catch((e) => setNotice((e as { text?: string })?.text ?? 'ошибка'))}>
              Показать пример
            </button>
          </div>
        </div>
        <div className="settings__col">
          <div className="card">
            <div className="card__title">Опрос</div>
            <Picker label="Состояние" value={p.status_sec} opts={[15, 30, 60]} unit="с" onChange={(v) => setPoll('status_sec', v)} />
            <Picker label="Логи" value={p.log_sec} opts={[30, 60, 300]} unit="с" onChange={(v) => setPoll('log_sec', v)} />
            <Picker label="Счётчики" value={p.data_sec} opts={[60, 300, 900]} unit="с" onChange={(v) => setPoll('data_sec', v)} />
            <div className="settings__hint">Не чаще, чем разрешает манифест.</div>
          </div>
          <div className="card">
            <div className="card__title">Общее</div>
            <Toggle on={autostart} onChange={(v) => { setAutostart(v); autostartSet(v).catch((e) => { setNotice((e as { text?: string })?.text ?? 'ошибка'); setAutostart(!v); }); }} label="Запуск при входе в Windows" />
            <Toggle on={settings.general.minimize_to_tray} onChange={(v) => patch({ general: { minimize_to_tray: v } })} label="Сворачивать в трей" />
            <div className="settings__fixed">Тема: тёмная · Язык: русский (фиксировано)</div>
          </div>
        </div>
      </div>

      <div className="card">
        <div className="card__title settings__agents-head">
          Агенты и пути подключения
          <button className="linkbtn" onClick={() => manifestsRescan()}>Проверить</button>
        </div>
        <AgentsTable agents={agents} />
      </div>

      {showClaude && <ClaudeSettings tickets={(settings.features?.tickets ?? {}) as ClaudeCfg} onSave={(k, v) => patch({ features: { tickets: { [k]: v } } })} />}

      <div className="card">
        <div className="card__title">Пути манифестов</div>
        <textarea className="settings__paths" value={paths} onChange={(e) => { setPaths(e.target.value); setPathsDirty(true); }} rows={Math.max(3, paths.split('\n').length)} spellCheck={false} />
        <div className="settings__paths-actions">
          <button className="btn btn--primary" disabled={!pathsDirty} onClick={savePaths}>Сохранить</button>
          {pathsDirty && <button className="btn" onClick={() => { setPaths(settings.manifest_paths.join('\n')); setPathsDirty(false); }}>Отмена</button>}
        </div>
      </div>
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
    <div className="card">
      <div className="card__title">Claude</div>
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

function Picker({ label, value, opts, unit, onChange }: { label: string; value: number; opts: number[]; unit: string; onChange: (v: number) => void }) {
  return (
    <div className="picker">
      <span className="picker__label">{label}</span>
      <div className="picker__opts">
        {opts.map((o) => (
          <button key={o} className={cx('picker__opt', value === o && 'picker__opt--on')} onClick={() => onChange(o)}>
            {o >= 60 ? `${o / 60} мин` : `${o} ${unit}`}
          </button>
        ))}
      </div>
    </div>
  );
}

function AgentsTable({ agents }: { agents: AgentRow[] }) {
  return (
    <div className="atable" style={{ overflowX: 'auto' }}>
      <table>
        <thead>
          <tr>
            <th>Модуль</th>
            <th>Способ</th>
            <th>Адрес</th>
            <th>Состояние</th>
            <th>Контракт</th>
            <th></th>
          </tr>
        </thead>
        <tbody>
          {agents.map((a) => (
            <AgentRowView key={a.module_id as string} a={a} />
          ))}
        </tbody>
      </table>
    </div>
  );
}

function AgentRowView({ a }: { a: AgentRow }) {
  const [token, setToken] = useState('');
  const lintCount = a.contract_lints.reduce((s, l) => s + l.count, 0) + a.manifest_lints.reduce((s, l) => s + l.count, 0);
  return (
    <tr className={cx(a.manifest_error && 'atable__err')}>
      <td>{a.name}</td>
      <td>{a.kind}</td>
      <td className="mono atable__addr">{a.address}</td>
      <td>
        <span className="atable__dot" style={{ background: STATE_COLOR[a.state as string] ?? 'var(--idle)' }} />
        {a.manifest_error ? <span className="atable__errtext">{a.manifest_error}</span> : (a.state as string)}
      </td>
      <td>
        {a.compat && (a.compat as { kind?: string }).kind === 'Newer' && <span className="badge badge--warn">агент новее</span>}
        {lintCount > 0 ? `${lintCount} замеч.` : '0 замеч.'}
      </td>
      <td className="atable__acts">
        {a.needs_token && (
          <span className="atable__token">
            <input className="atable__tokin" type="password" placeholder="токен" value={token} onChange={(e) => setToken(e.target.value)} />
            <button className="linkbtn" onClick={() => { agentTokenSet(a.module_id as string, token).then(() => setToken('')).catch(() => {}); }}>Задать</button>
          </span>
        )}
        <button className="linkbtn" onClick={() => moduleRefresh(a.module_id as string)}>Проверить</button>
      </td>
    </tr>
  );
}
