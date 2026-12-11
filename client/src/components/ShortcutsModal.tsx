import { useEffect } from 'react';
import { X } from 'lucide-react';
import { useAppStore } from '../store/useAppStore';

const SHORTCUTS: [string, string][] = [
  ['Ctrl+K', 'Quick switcher — jump to any channel or DM'],
  ['Ctrl+F', 'Search messages'],
  ['Ctrl+/', 'This shortcuts list'],
  ['Esc', 'Close dialog / menu'],
  ['Enter', 'Send message (or apply highlighted @mention)'],
  ['↑ / ↓', 'Navigate @mention suggestions while typing'],
  ['Shift+Enter', 'New line in composer']
];

export function ShortcutsModal() {
  const setActiveModal = useAppStore((s) => s.setActiveModal);

  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === 'Escape') setActiveModal(null);
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [setActiveModal]);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-xs nx-backdrop"
      onClick={() => setActiveModal(null)}
    >
      <div
        className="w-full max-w-md rounded-2xl border border-white/10 bg-[var(--nx-bg-elevated)] p-5 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="mb-3 flex items-center justify-between">
          <h3 className="text-base font-bold text-white">Keyboard Shortcuts</h3>
          <button
            type="button"
            onClick={() => setActiveModal(null)}
            className="rounded p-1 text-[var(--nx-text-muted)] hover:bg-white/10 hover:text-white cursor-pointer"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        <div className="space-y-2">
          {SHORTCUTS.map(([keys, desc]) => (
            <div key={keys} className="flex items-baseline gap-3">
              <span className="w-28 shrink-0 text-sm font-bold text-[var(--nx-horn)]">
                {keys}
              </span>
              <span className="text-sm text-[var(--nx-text-body)]">{desc}</span>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
