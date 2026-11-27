import type { DesktopSourceInfo } from '@nexus/shared';

export interface NexusDesktopBridge {
  isElectron: boolean;
  platform: string;
  getDesktopSources: () => Promise<DesktopSourceInfo[]>;
  selectDesktopSource: (sourceId: string, includeAudio: boolean) => Promise<boolean>;
  localServerControl: {
    start: () => Promise<{ running: boolean; port: number; error?: string }>;
    stop: () => Promise<{ running: boolean }>;
    status: () => Promise<{ running: boolean; port: number }>;
  };
  setPttShortcut: (accelerator: string | null) => Promise<boolean>;
  onPttTrigger: (callback: () => void) => () => void;
  onMuteToggle: (callback: () => void) => () => void;
}

declare global {
  interface Window {
    nexusDesktop?: NexusDesktopBridge;
  }
}
