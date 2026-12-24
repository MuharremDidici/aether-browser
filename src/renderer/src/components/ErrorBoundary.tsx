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

const FALLBACK_STRINGS: Record<string, { title: string; description: string; reload: string }> = {
  tr: {
    title: 'Bir şeyler ters gitti',
    description: 'Beklenmeyen bir arayüz hatası oluştu. Tarayıcı çerçevesini geri yüklemek için yenileyin.',
    reload: 'Arayüzü Yenile',
  },
  de: {
    title: 'Etwas ist schiefgelaufen',
    description: 'Ein unerwarteter Fehler der Oberfläche ist aufgetreten. Laden Sie neu, um den Browser wiederherzustellen.',
    reload: 'Oberfläche neu laden',
  },
  fr: {
    title: 'Un problème est survenu',
    description: 'Une erreur inattendue de l’interface s’est produite. Rechargez pour restaurer le navigateur.',
    reload: 'Recharger l’interface',
  },
  es: {
    title: 'Algo salió mal',
    description: 'Ocurrió un error inesperado en la interfaz. Recarga para restaurar el navegador.',
    reload: 'Recargar interfaz',
  },
  ar: {
    title: 'حدث خطأ ما',
    description: 'حدث خطأ غير متوقع في الواجهة. أعد التحميل لاستعادة إطار المتصفح.',
    reload: 'إعادة تحميل الواجهة',
  },
  he: {
    title: 'משהו השתבש',
    description: 'אירעה שגיאה בלתי צפויה בממשק. טען מחדש כדי לשחזר את חלון הדפדפן.',
    reload: 'טען ממשק מחדש',
  },
  fa: {
    title: 'مشکلی پیش آمد',
    description: 'خطای غیرمنتظره‌ای در رابط کاربری رخ داد. برای بازیابی مرورگر صفحه را دوباره بارگذاری کنید.',
    reload: 'بارگذاری مجدد رابط',
  },
  en: {
    title: 'Something went wrong',
    description: 'An unexpected interface error occurred. Reload to restore the browser chrome.',
    reload: 'Reload Interface',
  },
};

function resolveFallbackLocale(): string {
  if (typeof document !== 'undefined') {
    const docLang = document.documentElement?.lang?.slice(0, 2).toLowerCase();
    if (docLang && docLang in FALLBACK_STRINGS) return docLang;
  }
  if (typeof localStorage !== 'undefined') {
    try {
      const saved = localStorage.getItem('aether.language')?.slice(0, 2).toLowerCase();
      if (saved && saved in FALLBACK_STRINGS) return saved;
    } catch {
      // ignore
    }
  }
  if (typeof navigator !== 'undefined' && navigator.language) {
    const navLang = navigator.language.slice(0, 2).toLowerCase();
    if (navLang in FALLBACK_STRINGS) return navLang;
  }
  return 'en';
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

    const fallback = FALLBACK_STRINGS[resolveFallbackLocale()] ?? FALLBACK_STRINGS.en!;
    const title = this.props.title ?? fallback.title;
    const description = this.props.description ?? fallback.description;
    const reloadLabel = this.props.reloadLabel ?? fallback.reload;

    return (
      <div
        role="alert"
        className="flex flex-col items-center justify-center w-full h-full min-h-[200px] p-6 bg-chrome-bg text-chrome"
      >
        <div className="w-full max-w-md rounded-ae-2xl bg-chrome-surface border border-chrome p-6 shadow-ae-flyout space-y-4 text-center">
          <div
            className="mx-auto flex items-center justify-center w-11 h-11 rounded-ae-xl border"
            style={{
              backgroundColor: 'var(--aether-danger-bg)',
              borderColor: 'var(--aether-danger-border)',
              color: 'var(--aether-danger-fg)',
            }}
          >
            <AlertTriangle className="w-5 h-5" />
          </div>
          <div className="space-y-1.5">
            <h2 className="text-subhead font-bold text-chrome">{title}</h2>
            <p className="text-caption text-chrome-muted leading-relaxed">{description}</p>
            {this.state.errorMessage && (
              <p className="mt-2 px-2.5 py-1.5 rounded-ae-lg bg-chrome-elevated border border-chrome font-mono text-micro text-chrome-muted break-words">
                {this.state.errorMessage}
              </p>
            )}
          </div>
          <button
            type="button"
            onClick={this.handleReload}
            className="inline-flex items-center justify-center gap-2 px-4 py-2 rounded-ae-xl bg-accent text-[var(--aether-accent-fg)] text-caption font-semibold hover:opacity-90 transition-opacity"
          >
            <RotateCcw className="w-3.5 h-3.5" />
            {reloadLabel}
          </button>
        </div>
      </div>
    );
  }
}
