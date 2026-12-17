import { useEffect, useRef, useState } from 'react';
import { useStore } from '@/app/store';
import { actionRun, editsApplyReload, editsApplyRestart } from '@/bridge/commands';
import './ConfirmDialog.css';

/** Диалог подтверждения (спека 3.6): обязателен для primary/danger, в т. ч. с плиток Обзора. */
export function ConfirmDialog() {
  const confirm = useStore((s) => s.confirm);
  const close = useStore((s) => s.closeConfirm);
  // Имя модуля, а не id: в шапке диалога человеку понятнее (макет).
  const name = useStore((s) => (confirm ? s.modules[confirm.moduleId]?.manifest.name : null));
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const confirmRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    setBusy(false);
    setErr(null);
    if (!confirm) return;
    // Для опасных действий фокус ставится на «Отмена», для обычных — на кнопку подтверждения.
    const target = confirm.danger ? cancelRef.current : confirmRef.current;
    target?.focus();
  }, [confirm]);

  useEffect(() => {
    if (!confirm) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        if (!busy) close();
        return;
      }
      if (e.key === 'Tab') {
        e.preventDefault();
        if (document.activeElement === cancelRef.current) confirmRef.current?.focus();
        else cancelRef.current?.focus();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [confirm, busy, close]);

  if (!confirm) return null;

  const run = async () => {
    if (busy) return;
    setBusy(true);
    setErr(null);
    try {
      if (confirm.applyRestart) await editsApplyRestart(confirm.moduleId, true);
      else if (confirm.applyReload) await editsApplyReload(confirm.moduleId, true);
      else if (confirm.actionId) await actionRun(confirm.moduleId, confirm.actionId, true);
      close();
    } catch (e) {
      const msg = (e as { text?: string })?.text || (e instanceof Error ? e.message : 'Не удалось выполнить действие');
      setErr(msg);
      setBusy(false);
    }
  };

  return (
    <div className="cdlg__scrim" onClick={() => !busy && close()}>
      <div className={`cdlg ${confirm.danger ? 'cdlg--danger' : ''}`} role="dialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
        <div className="cdlg__eyebrow">ПОДТВЕРЖДЕНИЕ · {name ?? confirm.moduleId}</div>
        <div className="cdlg__title">{confirm.title}</div>
        <div className="cdlg__body">{confirm.body}</div>
        {err && <div className="cdlg__err" role="alert">{err}</div>}
        <div className="cdlg__actions">
          <button ref={cancelRef} className="btn" disabled={busy} onClick={close}>
            Отмена
          </button>
          <button ref={confirmRef} className={`btn ${confirm.danger ? 'btn--danger' : 'btn--primary'}`} disabled={busy} onClick={() => void run()}>
            {busy ? 'Выполняю…' : confirm.verb}
          </button>
        </div>
      </div>
    </div>
  );
}
