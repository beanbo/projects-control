import { useEffect, useMemo, useRef, useState } from 'react';
import { useStore } from '@/app/store';
import {
  pickHtmlFile,
  ticketsCancelCli,
  ticketsGet,
  ticketsHandoffGui,
  ticketsImportHtml,
  ticketsList,
  ticketsOpenAttachment,
  ticketsOpenPath,
  ticketsPromptPreview,
  ticketsPrompts,
  ticketsSetLocal,
  type Prompts,
  type TicketFull,
  type TicketRow,
} from '@/bridge/commands';
import { ticketsRunCli } from '@/bridge/commands';
import { fmtDateTime } from '@/lib/format';
import './TicketsTab.css';

const cx = (...c: Array<string | false | null | undefined>) => c.filter(Boolean).join(' ');

// Цвета статусов Mantis/локальных — эталон макета (mantis_bug_table).
const MANTIS_C: Record<string, string> = { new: '#7C8CF8', feedback: '#E3A63A', assigned: '#E3A63A', acknowledged: '#E3A63A', confirmed: '#F08A3E', resolved: '#4CC38A', closed: '#6B7280' };
const LOCAL_C: Record<string, string> = { queued: '#6B7280', understanding: '#7C8CF8', plan: '#7C8CF8', implementing: '#E3A63A', review: '#E3A63A', delivered: '#4CC38A' };
const mantisColor = (s: string) => MANTIS_C[s] ?? '#9AA1AC';
const localColor = (s: string) => LOCAL_C[s] ?? '#9AA1AC';
const tint = (c: string) => c + '24';

type Mode = 'gui' | 'cli';
const MODE_DESC: Record<Mode, string> = {
  gui: 'Промпт с номером тикета и путём к репозиторию копируется в буфер, окно Claude Desktop поднимается наверх (или запускается ярлык из настроек) — вставляете и ведёте диалог сами. Состояние запуска не отслеживается: результат смотрите в каталоге результатов.',
  cli: 'Фоновый запуск claude -p в каталоге репозитория; статус идёт / завершено / упало, вывод — в консоль ниже, отмена — завершение процесса. Для многоминутных задач ненадёжно.',
};

export function TicketsTab({ id }: { id: string }) {
  const bump = useStore((s) => s.featureBump[`tickets:${id}`] ?? 0);
  const [rows, setRows] = useState<TicketRow[]>([]);
  const [selId, setSelId] = useState<string | null>(null);
  const [prompts, setPrompts] = useState<Prompts>({ prompts: [], skills: [] });
  const [importing, setImporting] = useState(false);
  const [listErr, setListErr] = useState<string | null>(null);

  useEffect(() => {
    ticketsList(id)
      .then((r) => {
        setRows(r);
        setListErr(null);
        setSelId((cur) => (cur && r.some((t) => t.id === cur) ? cur : r[0]?.id ?? null));
      })
      .catch((e) => setListErr((e as { text?: string })?.text ?? 'не удалось прочитать тикеты'));
  }, [id, bump]);

  useEffect(() => {
    ticketsPrompts(id).then(setPrompts).catch(() => setPrompts({ prompts: [], skills: [] }));
  }, [id, bump]);

  return (
    <div className="tickets">
      <TicketList rows={rows} selId={selId} onPick={setSelId} onImport={() => setImporting(true)} err={listErr} />
      {selId ? (
        <TicketCard key={selId} moduleId={id} ticketId={selId} prompts={prompts} bump={bump} />
      ) : (
        <div className="tk-card tk-empty">Тикет не выбран.</div>
      )}
      {importing && (
        <ImportDialog
          moduleId={id}
          onClose={() => setImporting(false)}
          onDone={(row) => {
            setImporting(false);
            setSelId(row.id);
          }}
        />
      )}
    </div>
  );
}

function TicketList({ rows, selId, onPick, onImport, err }: { rows: TicketRow[]; selId: string | null; onPick: (id: string) => void; onImport: () => void; err: string | null }) {
  return (
    <div className="tk-list">
      <div className="tk-list__head">
        <div className="tk-list__title">
          Тикеты <span className="tk-list__sub">локальная копия Mantis · tickets/&lt;id&gt;/ticket.json</span>
        </div>
        <button className="tk-import" onClick={onImport}>
          + Импорт из Mantis
        </button>
      </div>
      {err && <div className="tk-err">{err}</div>}
      {rows.length === 0 && !err && <div className="tk-list__empty">Тикетов пока нет. Импортируйте сохранённую страницу Mantis.</div>}
      {rows.map((t) => (
        <button key={t.id} className={cx('tk-row', selId === t.id && 'tk-row--sel')} onClick={() => onPick(t.id)}>
          <div className="tk-row__top">
            <span className="tk-row__id mono">{t.id}</span>
            <span className="tk-row__sum">{t.summary}</span>
            {t.category && <span className="tk-row__cat mono">{t.category}</span>}
          </div>
          <div className="tk-row__meta">
            <span style={{ color: mantisColor(t.status) }}>Mantis · {t.status || '—'}</span>
            <span style={{ color: localColor(t.local) }}>{t.local}</span>
            <span className="tk-row__handler">{t.handler}</span>
            <span className="tk-row__spacer" />
            <span className="mono tk-row__upd">{t.updated}</span>
          </div>
        </button>
      ))}
      <div className="tk-list__foot">
        Статусы Mantis: new / feedback / assigned / resolved / closed · локальные: queued → understanding → plan → implementing → review → delivered
      </div>
    </div>
  );
}

const LOCAL_STATES = ['queued', 'understanding', 'plan', 'implementing', 'review', 'delivered'] as const;

function TicketCard({ moduleId, ticketId, prompts, bump }: { moduleId: string; ticketId: string; prompts: Prompts; bump: number }) {
  const [full, setFull] = useState<TicketFull | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [actionErr, setActionErr] = useState<string | null>(null);
  const [branchDraft, setBranchDraft] = useState('');

  useEffect(() => {
    ticketsGet(moduleId, ticketId)
      .then((f) => {
        setFull(f);
        setBranchDraft(f.local.branch ?? '');
        setErr(null);
      })
      .catch((e) => setErr((e as { text?: string })?.text ?? 'не удалось прочитать тикет'));
  }, [moduleId, ticketId, bump]);

  // Опрос хвоста, пока claude -p выполняется.
  useEffect(() => {
    if (full?.cli?.state !== 'running') return;
    const t = setInterval(() => {
      ticketsGet(moduleId, ticketId).then(setFull).catch(() => {});
    }, 1500);
    return () => clearInterval(t);
  }, [moduleId, ticketId, full?.cli?.state]);

  if (err) return <div className="tk-card tk-err">{err}</div>;
  if (!full) return <div className="tk-card tk-empty">Загрузка…</div>;

  const t = full.ticket;
  const updateLocal = async (patch: Record<string, unknown>) => {
    setActionErr(null);
    try {
      await ticketsSetLocal(moduleId, ticketId, patch);
    } catch (e) {
      setActionErr((e as { text?: string })?.text ?? 'не удалось обновить локальное состояние');
    }
  };
  const commitBranch = () => {
    const clean = branchDraft.trim();
    if (clean !== (full.local.branch ?? '')) {
      void updateLocal({ branch: clean });
    }
  };

  return (
    <div className="tk-card">
      <div className="tk-card__head">
        <span className="mono tk-card__id">{t.id}</span>
        <span className="tk-pill" style={{ color: mantisColor(t.status), background: tint(mantisColor(t.status)) }}>
          Mantis · {t.status || '—'}
        </span>
        <select
          className="tk-pill tk-state-sel"
          aria-label="Локальный статус тикета"
          value={full.local.state}
          style={{ color: localColor(full.local.state), background: tint(localColor(full.local.state)) }}
          onChange={(e) => void updateLocal({ state: e.target.value })}
        >
          {LOCAL_STATES.map((st) => (
            <option key={st} value={st}>
              {st}
            </option>
          ))}
        </select>
        <span className="tk-card__spacer" />
        {t.source_host && <span className="tk-card__src">источник: {t.source_host}</span>}
      </div>
      <div className="tk-card__sum">{t.summary}</div>
      <div className="tk-grid">
        <Field label="Категория" value={t.category} />
        <Field label="Handler · reporter" value={`${t.handler || '—'} · ${t.reporter || '—'}`} />
        <Field label="Приоритет · серьёзность" value={`${t.priority || '—'} · ${t.severity || '—'}`} />
        <Field label="Подан" value={t.submitted} mono />
        <Field label="Обновлён" value={t.updated} mono />
        <div className="tk-field">
          <div className="tk-field__l">Ветка</div>
          <input
            className="tk-branch-in mono"
            value={branchDraft}
            placeholder="не указана"
            spellCheck={false}
            onChange={(e) => setBranchDraft(e.target.value)}
            onBlur={commitBranch}
            onKeyDown={(e) => {
              if (e.key === 'Enter') (e.target as HTMLInputElement).blur();
            }}
          />
        </div>
      </div>
      {actionErr && <div className="tk-err" role="alert">{actionErr}</div>}
      {t.description && <div className="tk-desc">{t.description}</div>}
      {t.bugnotes.length > 0 && (
        <div className="tk-block">
          <div className="tk-block__title">Заметки Mantis (bugnotes)</div>
          {t.bugnotes.map((n, i) => (
            <div key={i} className="tk-note">
              {n}
            </div>
          ))}
        </div>
      )}
      {full.links.length > 0 && (
        <div className="tk-block">
          <div className="tk-block__title">Локально</div>
          {full.links.map((ln, i) => (
            <div key={i} className="tk-link">
              <span className="tk-link__k">{ln.kind === 'attachment' ? 'вложение' : ln.kind === 'branch' ? 'ветка' : ln.label}</span>
              {ln.rel ? (
                <button
                  className="linkbtn mono tk-link__v"
                  onClick={() => void ticketsOpenPath(moduleId, ln.rel!).catch((e) => setActionErr((e as { text?: string })?.text ?? 'не удалось открыть путь'))}
                >
                  {ln.rel} ↗
                </button>
              ) : ln.attachment_index != null ? (
                <button
                  className="linkbtn mono tk-link__v"
                  onClick={() =>
                    void ticketsOpenAttachment(moduleId, ticketId, ln.attachment_index!).catch((e) =>
                      setActionErr((e as { text?: string })?.text ?? 'не удалось открыть вложение'),
                    )
                  }
                >
                  {ln.label} ↗
                </button>
              ) : (
                <span className="mono tk-link__v">{ln.kind === 'branch' || ln.kind === 'attachment' ? ln.label : '—'}</span>
              )}
            </div>
          ))}
        </div>
      )}
      <ClaudeBlock moduleId={moduleId} ticketId={ticketId} prompts={prompts} cli={full.cli} runs={full.local.runs} />
    </div>
  );
}

function Field({ label, value, mono }: { label: string; value: string; mono?: boolean }) {
  return (
    <div className="tk-field">
      <div className="tk-field__l">{label}</div>
      <div className={cx('tk-field__v', mono && 'mono')}>{value || '—'}</div>
    </div>
  );
}

function ClaudeBlock({
  moduleId,
  ticketId,
  prompts,
  cli,
  runs,
}: {
  moduleId: string;
  ticketId: string;
  prompts: Prompts;
  cli: { state: string; output_tail: string } | null;
  runs: Array<{ ts: string; mode: string; label: string; note: string; matched_process: string | null; state: string | null }>;
}) {
  const [mode, setMode] = useState<Mode>('gui');
  const [preset, setPreset] = useState<string | null>(null);
  const [free, setFree] = useState('');
  const [preview, setPreview] = useState('');
  const [fullAccess, setFullAccess] = useState(false);
  const [confirmRun, setConfirmRun] = useState(false);
  const [handoff, setHandoff] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const handoffTimer = useRef<ReturnType<typeof setTimeout>>();

  // Превью промпта (nonce превью ≠ nonce запуска).
  useEffect(() => {
    let alive = true;
    ticketsPromptPreview(moduleId, ticketId, preset, free)
      .then((p) => alive && setPreview(p))
      .catch(() => alive && setPreview(''));
    return () => {
      alive = false;
    };
  }, [moduleId, ticketId, preset, free]);

  useEffect(() => () => clearTimeout(handoffTimer.current), []);

  const label = useMemo(() => {
    const p = prompts.prompts.find((x) => x.id === preset);
    if (p) return p.label.replace(/^▶\s*/, '');
    const f = free.trim();
    if (f) return 'промпт: ' + f.slice(0, 40) + (f.length > 40 ? '…' : '');
    return 'выполнить тикет';
  }, [prompts, preset, free]);

  const runGui = async () => {
    setBusy(true);
    setErr(null);
    try {
      const p = await ticketsPromptPreview(moduleId, ticketId, preset, free);
      await ticketsHandoffGui(moduleId, ticketId, label, p);
      clearTimeout(handoffTimer.current);
      setHandoff('Промпт скопирован в буфер · окно Claude Desktop выведено наверх — вставьте Ctrl+V.');
      handoffTimer.current = setTimeout(() => setHandoff(null), 8000);
    } catch (e) {
      setErr((e as { text?: string })?.text ?? 'не удалось передать в Claude');
    } finally {
      setBusy(false);
    }
  };

  const runCli = async () => {
    setBusy(true);
    setErr(null);
    setConfirmRun(false);
    try {
      await ticketsRunCli(moduleId, ticketId, label, preset, free, fullAccess);
    } catch (e) {
      setErr((e as { text?: string })?.text ?? 'не удалось запустить claude -p');
    } finally {
      setBusy(false);
    }
  };

  const onRun = () => {
    if (mode === 'gui') void runGui();
    else if (fullAccess) setConfirmRun(true);
    else void runCli();
  };

  const running = cli?.state === 'running';
  const runLabel = mode === 'gui' ? '⧉ В буфер и в Claude' : '▶ Запустить';

  return (
    <div className="tk-claude">
      <div className="tk-claude__head">
        <span className="tk-claude__title">Claude</span>
        <div className="tk-modes">
          {(['gui', 'cli'] as Mode[]).map((m) => (
            <button key={m} className={cx('tk-mode', mode === m && 'tk-mode--on')} onClick={() => setMode(m)}>
              {m === 'gui' ? 'Claude GUI' : 'claude -p'}
            </button>
          ))}
        </div>
      </div>
      <div className="tk-claude__desc">{MODE_DESC[mode]}</div>

      <div className="tk-chips">
        {prompts.prompts.map((p) => (
          <button key={p.id} className={cx('tk-chip', preset === p.id && 'tk-chip--on')} onClick={() => setPreset(preset === p.id ? null : p.id)}>
            {p.label}
          </button>
        ))}
        {prompts.skills.map((s) => (
          <span key={s} className="tk-chip tk-chip--skill mono" title="навыки применяются автоматически">
            {s}
          </span>
        ))}
      </div>

      <textarea
        className="tk-free"
        value={free}
        onChange={(e) => setFree(e.target.value)}
        placeholder="свободный промпт для Claude по этому тикету…"
        rows={2}
      />

      <div className="tk-preview">
        <div className="tk-preview__text mono">{preview || '—'}</div>
        <div className="tk-preview__foot">
          <span className="mono tk-preview__meta">{mode === 'cli' ? `claude -p · тикет ${ticketId} · ${fullAccess ? 'полный доступ' : 'план'}` : `Claude GUI · тикет ${ticketId}`}</span>
          <button className="btn btn--primary tk-run" disabled={busy || running} onClick={onRun}>
            {busy ? 'Готовлю…' : runLabel}
          </button>
        </div>
      </div>

      {mode === 'cli' && (
        <label className="tk-fullacc">
          <input type="checkbox" checked={fullAccess} onChange={(e) => setFullAccess(e.target.checked)} />
          полный доступ (acceptEdits) — Claude правит файлы без подтверждения
        </label>
      )}

      {confirmRun && (
        <div className="tk-confirm">
          <span>Запустить claude -p с полным доступом? Claude сможет менять файлы репозитория без подтверждения.</span>
          <div className="tk-confirm__acts">
            <button className="btn btn--danger-outline" onClick={() => void runCli()}>
              Запустить с полным доступом
            </button>
            <button className="btn" onClick={() => setConfirmRun(false)}>
              Отмена
            </button>
          </div>
        </div>
      )}

      {handoff && (
        <div className="tk-handoff">
          <span className="tk-handoff__dot" />
          <span className="tk-handoff__text">{handoff}</span>
          <button className="tk-handoff__x" onClick={() => setHandoff(null)}>
            ✕
          </button>
        </div>
      )}

      {err && <div className="tk-err">{err}</div>}

      {cli && (
        <div className={cx('tk-cli', running && 'tk-cli--run')}>
          <div className="tk-cli__head">
            <span>claude -p · {cli.state === 'running' ? 'идёт…' : cli.state === 'done' ? 'завершено' : cli.state === 'failed' ? 'упало' : cli.state === 'killed' || cli.state === 'cancelled' ? 'отменено' : cli.state}</span>
            {running && (
              <button className="linkbtn" onClick={() => void ticketsCancelCli(moduleId, ticketId).catch((e) => setErr((e as { text?: string })?.text ?? 'не удалось отменить запуск'))}>
                отменить
              </button>
            )}
          </div>
          {cli.output_tail && <pre className="tk-cli__out mono">{cli.output_tail}</pre>}
        </div>
      )}

      {runs.length > 0 && (
        <div className="tk-runs">
          {[...runs].reverse().map((r, i) => (
            <div key={i} className="tk-run-row">
              <span className="tk-run-row__dot" style={{ background: r.state === 'running' ? 'var(--suspect)' : r.state === 'failed' ? 'var(--err)' : r.mode === 'gui' ? 'var(--idle)' : 'var(--ok)' }} />
              <span className="mono tk-run-row__label">{r.label}</span>
              <span className="mono tk-run-row__when">{fmtDateTime(r.ts)}</span>
              <span className="tk-run-row__note">{r.note}</span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function ImportDialog({ moduleId, onClose, onDone }: { moduleId: string; onClose: () => void; onDone: (row: TicketRow) => void }) {
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !busy) {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [busy, onClose]);

  const doImport = async (path: string | null, body: string | null) => {
    setBusy(true);
    setErr(null);
    try {
      const row = await ticketsImportHtml(moduleId, path, body);
      onDone(row);
    } catch (e) {
      setErr((e as { text?: string })?.text ?? 'не удалось разобрать HTML');
    } finally {
      setBusy(false);
    }
  };

  const pick = async () => {
    try {
      const path = await pickHtmlFile();
      if (path) await doImport(path, null);
    } catch (e) {
      setErr((e as { text?: string })?.text ?? 'не удалось открыть файл');
    }
  };

  return (
    <div className="tk-modal" onClick={onClose}>
      <div className="tk-modal__box" onClick={(e) => e.stopPropagation()}>
        <div className="tk-modal__title">Импорт тикета из Mantis</div>
        <div className="tk-modal__body">
          Выберите сохранённую страницу Mantis (HTML) или вставьте её содержимое. Разбор по схеме mantis_bug_table: id, summary, status, handler, категория, приоритет, серьёзность, bugnotes, вложения. Прямого доступа к базе Mantis с этой машины нет.
        </div>
        <button className="btn btn--primary" disabled={busy} onClick={() => void pick()}>
          Выбрать HTML-файл…
        </button>
        <div className="tk-modal__or">или вставьте HTML</div>
        <textarea className="tk-modal__ta mono" value={text} onChange={(e) => setText(e.target.value)} rows={6} placeholder="<table class=&quot;bug&quot;>…" />
        {err && <div className="tk-err">{err}</div>}
        <div className="tk-modal__acts">
          <button className="btn btn--primary" disabled={busy || !text.trim()} onClick={() => void doImport(null, text)}>
            Импортировать
          </button>
          <button className="btn" onClick={onClose}>
            Отмена
          </button>
        </div>
      </div>
    </div>
  );
}
