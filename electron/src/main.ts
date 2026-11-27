import {
  app,
  BrowserWindow,
  desktopCapturer,
  globalShortcut,
  ipcMain,
  session,
  shell
} from 'electron';
import { spawn, type ChildProcess } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import type { DesktopSourceInfo } from '@unicorn/shared';

// Optimize Chromium for high-FPS local GPU screen capture & WebRTC encoding
app.commandLine.appendSwitch('ignore-gpu-blocklist');
app.commandLine.appendSwitch('enable-gpu-rasterization');
app.commandLine.appendSwitch('disable-background-timer-throttling');
app.commandLine.appendSwitch('disable-renderer-backgrounding');
app.commandLine.appendSwitch('disable-backgrounding-occluded-windows');
app.commandLine.appendSwitch(
  'enable-features',
  'MediaFoundationD3D11VideoCapture,PlatformHEVCEncoderSupport'
);

const LOCAL_PORT = 3001;
let mainWindow: BrowserWindow | null = null;
let localServerProcess: ChildProcess | null = null;
let currentPttShortcut: string | null = null;

let pendingSource: { sourceId: string; includeAudio: boolean } | null = null;

function checkLocalHealth(port: number): Promise<boolean> {
  return new Promise((resolve) => {
    const req = http.get(`http://127.0.0.1:${port}/api/health`, (res) => {
      res.resume();
      resolve(res.statusCode === 200);
    });
    req.on('error', () => resolve(false));
    req.setTimeout(800, () => {
      req.destroy();
      resolve(false);
    });
  });
}

function toElectronAccelerator(code: string): string | null {
  if (!code) return null;
  if (/^F([1-9]|1[0-2])$/i.test(code)) return code.toUpperCase();
  if (code.startsWith('Key') && code.length === 4) {
    return `Alt+${code.slice(3).toUpperCase()}`;
  }
  if (code === 'Backquote') return 'Alt+`';
  if (code === 'CapsLock') return null;
  return null;
}

function createWindow(): void {
  const win = new BrowserWindow({
    width: 1320,
    height: 840,
    minWidth: 960,
    minHeight: 620,
    title: 'Unicorn',
    backgroundColor: '#1e1f22',
    titleBarStyle: 'hidden',
    titleBarOverlay: {
      color: '#1e1f22',
      symbolColor: '#dbdee1',
      height: 32
    },
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false
    }
  });

  win.webContents.setWindowOpenHandler(({ url }) => {
    if (url.startsWith('http://') || url.startsWith('https://')) {
      void shell.openExternal(url);
    }
    return { action: 'deny' };
  });

  const devUrl = process.env.UNICORN_DEV_URL ?? process.env.NEXUS_DEV_URL;
  if (devUrl) {
    void win.loadURL(devUrl);
  } else {
    const clientHtml = path.resolve(__dirname, '../../client/dist/index.html');
    void win.loadFile(clientHtml);
  }

  mainWindow = win;
}

app.whenReady().then(() => {
  session.defaultSession.setPermissionRequestHandler((_webContents, permission, callback) => {
    const allowed = new Set([
      'media',
      'display-capture',
      'audioCapture',
      'videoCapture',
      'clipboard-read',
      'clipboard-sanitized-write'
    ]);
    callback(allowed.has(permission));
  });

  session.defaultSession.setDisplayMediaRequestHandler(async (_request, callback) => {
    const selection = pendingSource;
    pendingSource = null;
    try {
      const sources = await desktopCapturer.getSources({ types: ['screen', 'window'] });
      const chosen =
        (selection && sources.find((s) => s.id === selection.sourceId)) ?? sources[0];
      const includeAudio = selection?.includeAudio ?? true;

      if (!chosen) {
        callback({});
        return;
      }

      if (includeAudio && process.platform === 'win32') {
        callback({ video: chosen, audio: 'loopback' });
      } else {
        callback({ video: chosen });
      }
    } catch {
      callback({});
    }
  });

  ipcMain.handle('unicorn:get-sources', async (): Promise<DesktopSourceInfo[]> => {
    const sources = await desktopCapturer.getSources({
      types: ['screen', 'window'],
      thumbnailSize: { width: 320, height: 180 },
      fetchWindowIcons: true
    });
    return sources.map((s) => ({
      id: s.id,
      name: s.name,
      kind: s.id.startsWith('screen:') ? 'screen' : 'window',
      thumbnailDataUrl: s.thumbnail.toDataURL(),
      appIconDataUrl: s.appIcon && !s.appIcon.isEmpty() ? s.appIcon.toDataURL() : null,
      displayId: s.display_id || undefined
    }));
  });

  ipcMain.handle(
    'unicorn:select-source',
    (_event, payload: { sourceId: string; includeAudio: boolean }) => {
      pendingSource = payload;
      return true;
    }
  );

  ipcMain.handle('unicorn:local-server-status', async () => {
    const running = await checkLocalHealth(LOCAL_PORT);
    return { running, port: LOCAL_PORT };
  });

  ipcMain.handle('unicorn:local-server-start', async () => {
    if (await checkLocalHealth(LOCAL_PORT)) {
      return { running: true, port: LOCAL_PORT };
    }

    const repoRoot = path.resolve(__dirname, '../..');
    const distEntry = path.join(repoRoot, 'server', 'dist', 'index.js');
    if (!fs.existsSync(distEntry)) {
      return {
        running: false,
        port: LOCAL_PORT,
        error: 'Server build not found. Run "npm run build" or "npm run dev" first.'
      };
    }

    localServerProcess = spawn('node', [distEntry], {
      cwd: path.join(repoRoot, 'server'),
      env: { ...process.env, UNICORN_PORT: String(LOCAL_PORT) },
      stdio: 'ignore'
    });

    for (let i = 0; i < 20; i++) {
      await new Promise((r) => setTimeout(r, 250));
      if (await checkLocalHealth(LOCAL_PORT)) {
        return { running: true, port: LOCAL_PORT };
      }
    }

    return { running: false, port: LOCAL_PORT, error: 'Timed out waiting for local server' };
  });

  ipcMain.handle('unicorn:local-server-stop', async () => {
    if (localServerProcess) {
      localServerProcess.kill();
      localServerProcess = null;
    }
    return { running: false };
  });

  ipcMain.handle('unicorn:set-ptt-shortcut', (_event, code: string | null) => {
    if (currentPttShortcut) {
      globalShortcut.unregister(currentPttShortcut);
      currentPttShortcut = null;
    }
    if (!code) return true;
    const accel = toElectronAccelerator(code);
    if (!accel) return false;
    try {
      const ok = globalShortcut.register(accel, () => {
        mainWindow?.webContents.send('unicorn:ptt-trigger');
      });
      if (ok) currentPttShortcut = accel;
      return ok;
    } catch {
      return false;
    }
  });

  globalShortcut.register('CommandOrControl+Shift+M', () => {
    mainWindow?.webContents.send('unicorn:mute-toggle');
  });

  createWindow();

  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0) {
      createWindow();
    }
  });
});

app.on('will-quit', () => {
  globalShortcut.unregisterAll();
  if (localServerProcess) {
    localServerProcess.kill();
    localServerProcess = null;
  }
});

app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') {
    app.quit();
  }
});
