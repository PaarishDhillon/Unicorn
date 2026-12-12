// Free color themes (mirrors the desktop app's theme engine).
// The actual palettes live in index.css as [data-theme="..."] variable
// blocks; this module owns the ids/names, preview swatches, persistence,
// and applying the chosen theme to <html data-theme="...">.

export interface ThemeDef {
  id: string;
  name: string;
  swatch: {
    rail: string;
    sidebar: string;
    main: string;
    accent: string;
    horn: string;
  };
}

export const THEMES: ThemeDef[] = [
  {
    id: 'liquid-glass',
    name: 'Glacier',
    swatch: { rail: '#101629', sidebar: '#151e33', main: '#131b2e', accent: '#485ad0', horn: '#afc8ff' }
  },
  {
    id: 'slate',
    name: 'Classic Slate',
    swatch: { rail: '#1e1f22', sidebar: '#2b2d31', main: '#313338', accent: '#5865f2', horn: '#fee75c' }
  },
  {
    id: 'unicorn',
    name: 'Unicorn Night',
    swatch: { rail: '#150e2e', sidebar: '#1e153f', main: '#251c46', accent: '#8a63ff', horn: '#f5c451' }
  },
  {
    id: 'ocean',
    name: 'Deep Ocean',
    swatch: { rail: '#081826', sidebar: '#0c2438', main: '#0f2f47', accent: '#00a8fc', horn: '#f5c451' }
  },
  {
    id: 'ember',
    name: 'Ember Sunset',
    swatch: { rail: '#200f0d', sidebar: '#2e1712', main: '#381d16', accent: '#ff7a45', horn: '#ffd166' }
  },
  {
    id: 'forest',
    name: 'Forest',
    swatch: { rail: '#0a1f14', sidebar: '#10291b', main: '#143322', accent: '#57f287', horn: '#f5c451' }
  },
  {
    id: 'rose',
    name: 'Rosé',
    swatch: { rail: '#210a17', sidebar: '#2e1222', main: '#381a2c', accent: '#ef5da8', horn: '#f5c451' }
  },
  {
    id: 'oled',
    name: 'OLED Mono',
    swatch: { rail: '#000000', sidebar: '#0a0a0a', main: '#121212', accent: '#8a8a8a', horn: '#d6d6d6' }
  },
  {
    id: 'sakura',
    name: 'Sakura',
    swatch: { rail: '#241430', sidebar: '#2e1b3d', main: '#38234a', accent: '#ef9bd8', horn: '#ffe08a' }
  }
];

const STORAGE_KEY = 'unicorn-theme';
export const DEFAULT_THEME = 'liquid-glass';

export function getStoredTheme(): string {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (saved && THEMES.some((t) => t.id === saved)) return saved;
  } catch {
    // storage unavailable (private mode etc.) — fall through to default
  }
  return DEFAULT_THEME;
}

export function applyTheme(id: string): void {
  const valid = THEMES.some((t) => t.id === id) ? id : DEFAULT_THEME;
  document.documentElement.dataset.theme = valid;
  try {
    localStorage.setItem(STORAGE_KEY, valid);
  } catch {
    // ignore persistence failures
  }
}
