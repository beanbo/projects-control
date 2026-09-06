import { useStore } from '@/app/store';
import { actionRun, editsApplyRestart } from '@/bridge/commands';
import './ConfirmDialog.css';

/** Диалог подтверждения (спека 3.6): обязателен для primary/danger, в т. ч. с плиток Обзора. */
export function ConfirmDialog() {
  const confirm = useStore((s) => s.confirm);
  const close = useStore((s) => s.closeConfirm);
  // Имя модуля, а не id: в шапке диалога человеку понятнее (макет).
  const name = useStore((s) => (confirm ? s.modules[confirm.moduleId]?.manifest.name : null));
  if (!confirm) return null;

  const run = async () => {
    try {
      if (confirm.applyRestart) await editsApplyRestart(confirm.moduleId, true);
      else if (confirm.actionId) await actionRun(confirm.moduleId, confirm.actionId, true);
    } catch (e) {
      console.error('action', e);
    }
    close();
  };

  return (
    <div className="cdlg__scrim" onClick={close}>
      <div className={`cdlg ${confirm.danger ? 'cdlg--danger' : ''}`} onClick={(e) => e.stopPropagation()}>
        <div className="cdlg__eyebrow">ПОДТВЕРЖДЕНИЕ · {name ?? confirm.moduleId}</div>
        <div className="cdlg__title">{confirm.title}</div>
        <div className="cdlg__body">{confirm.body}</div>
        <div className="cdlg__actions">
          <button className="btn" onClick={close}>
            Отмена
          </button>
          <button className={`btn ${confirm.danger ? 'btn--danger' : 'btn--primary'}`} onClick={run}>
            {confirm.verb}
          </button>
        </div>
      </div>
    </div>
  );
}
