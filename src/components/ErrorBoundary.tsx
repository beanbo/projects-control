import { Component, type ErrorInfo, type ReactNode } from 'react';
import { useStore } from '@/app/store';
import './ErrorBoundary.css';

interface Props {
  children: ReactNode;
}

interface State {
  error: Error | null;
}

/** Верхнеуровневый предохранитель UI: вместо пустого чёрного экрана даёт восстановление маршрута. */
export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error('UI render error', error, info.componentStack);
  }

  private goOverview = () => {
    useStore.getState().navigate({ kind: 'overview' });
    this.setState({ error: null });
  };

  private reload = () => {
    window.location.reload();
  };

  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div className="eb">
        <div className="eb__box">
          <div className="eb__eyebrow">ОШИБКА ИНТЕРФЕЙСА</div>
          <div className="eb__title">Не удалось отрисовать экран</div>
          <div className="eb__msg mono">{this.state.error.message || 'Неизвестная ошибка'}</div>
          <div className="eb__hint">Ядро и опрос агентов продолжают работу в фоне. Можно вернуться на Обзор или перезагрузить интерфейс.</div>
          <div className="eb__actions">
            <button type="button" className="btn btn--primary" onClick={this.goOverview}>
              Вернуться на Обзор
            </button>
            <button type="button" className="btn" onClick={this.reload}>
              Перезагрузить интерфейс
            </button>
          </div>
        </div>
      </div>
    );
  }
}
