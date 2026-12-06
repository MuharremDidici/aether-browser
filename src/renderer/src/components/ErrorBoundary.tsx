import React from 'react';
import { AlertTriangle, RotateCcw } from 'lucide-react';

export interface ErrorBoundaryProps {
  children: React.ReactNode;
  title?: string;
  description?: string;
  reloadLabel?: string;
  onReset?: () => void;
}

interface ErrorBoundaryState {
  hasError: boolean;
  errorMessage: string;
}

export class ErrorBoundary extends React.Component<ErrorBoundaryProps, ErrorBoundaryState> {
  constructor(props: ErrorBoundaryProps) {
    super(props);
    this.state = { hasError: false, errorMessage: '' };
  }

  static getDerivedStateFromError(error: unknown): ErrorBoundaryState {
    const message = error instanceof Error ? error.message : String(error ?? 'Unknown error');
    return { hasError: true, errorMessage: message };
  }

  componentDidCatch(error: unknown, info: React.ErrorInfo): void {
    console.error('[ErrorBoundary] Uncaught UI error:', error, info.componentStack);
  }

  private handleReload = (): void => {
    if (this.props.onReset) {
      this.setState({ hasError: false, errorMessage: '' });
      this.props.onReset();
      return;
    }
    if (typeof window !== 'undefined' && typeof window.location?.reload === 'function') {
      window.location.reload();
    }
  };

  render(): React.ReactNode {
    if (!this.state.hasError) {
      return this.props.children;
    }

    const title = this.props.title ?? 'Something went wrong';
    const description =
      this.props.description ??
      'An unexpected interface error occurred. Reload to restore the browser chrome.';
    const reloadLabel = this.props.reloadLabel ?? 'Reload Interface';

    return (
      <div
        role="alert"
        className="flex flex-col items-center justify-center w-full h-full min-h-[200px] p-6 bg-chrome-bg text-chrome"
      >
        <div className="w-full max-w-md rounded-2xl bg-chrome-surface border border-chrome p-6 shadow-lg space-y-4 text-center">
          <div
            className="mx-auto flex items-center justify-center w-11 h-11 rounded-xl border"
            style={{
              backgroundColor: 'var(--aether-danger-bg)',
              borderColor: 'var(--aether-danger-border)',
              color: 'var(--aether-danger-fg)',
            }}
          >
            <AlertTriangle className="w-5 h-5" />
          </div>
          <div className="space-y-1.5">
            <h2 className="text-[15px] font-bold text-chrome">{title}</h2>
            <p className="text-[12px] text-chrome-muted leading-relaxed">{description}</p>
            {this.state.errorMessage && (
              <p className="mt-2 px-2.5 py-1.5 rounded-lg bg-chrome-elevated border border-chrome font-mono text-[11px] text-chrome-muted break-words">
                {this.state.errorMessage}
              </p>
            )}
          </div>
          <button
            type="button"
            onClick={this.handleReload}
            className="inline-flex items-center justify-center gap-2 px-4 py-2 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90 transition-opacity"
          >
            <RotateCcw className="w-3.5 h-3.5" />
            {reloadLabel}
          </button>
        </div>
      </div>
    );
  }
}
