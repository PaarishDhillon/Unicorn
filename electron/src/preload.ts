import { contextBridge, ipcRenderer } from 'electron';
import type { DesktopSourceInfo } from '@nexus/shared';

contextBridge.exposeInMainWorld('nexusDesktop', {
  isElectron: true,
  platform: process.platform,

  getDesktopSources: (): Promise<DesktopSourceInfo[]> =>
    ipcRenderer.invoke('nexus:get-sources'),

  selectDesktopSource: (sourceId: string, includeAudio: boolean): Promise<boolean> =>
    ipcRenderer.invoke('nexus:select-source', { sourceId, includeAudio }),

  localServerControl: {
    start: (): Promise<{ running: boolean; port: number; error?: string }> =>
      ipcRenderer.invoke('nexus:local-server-start'),
    stop: (): Promise<{ running: boolean }> =>
      ipcRenderer.invoke('nexus:local-server-stop'),
    status: (): Promise<{ running: boolean; port: number }> =>
      ipcRenderer.invoke('nexus:local-server-status')
  },

  setPttShortcut: (accelerator: string | null): Promise<boolean> =>
    ipcRenderer.invoke('nexus:set-ptt-shortcut', accelerator),

  onPttTrigger: (callback: () => void) => {
    const handler = () => callback();
    ipcRenderer.on('nexus:ptt-trigger', handler);
    return () => ipcRenderer.removeListener('nexus:ptt-trigger', handler);
  },

  onMuteToggle: (callback: () => void) => {
    const handler = () => callback();
    ipcRenderer.on('nexus:mute-toggle', handler);
    return () => ipcRenderer.removeListener('nexus:mute-toggle', handler);
  }
});
