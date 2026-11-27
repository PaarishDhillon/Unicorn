import { contextBridge, ipcRenderer } from 'electron';
import type { DesktopSourceInfo } from '@unicorn/shared';

contextBridge.exposeInMainWorld('unicornDesktop', {
  isElectron: true,
  platform: process.platform,

  getDesktopSources: (): Promise<DesktopSourceInfo[]> =>
    ipcRenderer.invoke('unicorn:get-sources'),

  selectDesktopSource: (sourceId: string, includeAudio: boolean): Promise<boolean> =>
    ipcRenderer.invoke('unicorn:select-source', { sourceId, includeAudio }),

  localServerControl: {
    start: (): Promise<{ running: boolean; port: number; error?: string }> =>
      ipcRenderer.invoke('unicorn:local-server-start'),
    stop: (): Promise<{ running: boolean }> =>
      ipcRenderer.invoke('unicorn:local-server-stop'),
    status: (): Promise<{ running: boolean; port: number }> =>
      ipcRenderer.invoke('unicorn:local-server-status')
  },

  setPttShortcut: (accelerator: string | null): Promise<boolean> =>
    ipcRenderer.invoke('unicorn:set-ptt-shortcut', accelerator),

  onPttTrigger: (callback: () => void) => {
    const handler = () => callback();
    ipcRenderer.on('unicorn:ptt-trigger', handler);
    return () => ipcRenderer.removeListener('unicorn:ptt-trigger', handler);
  },

  onMuteToggle: (callback: () => void) => {
    const handler = () => callback();
    ipcRenderer.on('unicorn:mute-toggle', handler);
    return () => ipcRenderer.removeListener('unicorn:mute-toggle', handler);
  }
});
