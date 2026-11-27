import { spawn, spawnSync } from 'node:child_process';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const rootDir = path.resolve(__dirname, '..');
const isWin = process.platform === 'win32';
const npmCmd = isWin ? 'npm.cmd' : 'npm';

function waitForUrl(url, timeoutMs = 20000) {
  const started = Date.now();
  return new Promise((resolve, reject) => {
    const check = () => {
      const req = http.get(url, (res) => {
        res.resume();
        if (res.statusCode && res.statusCode < 500) {
          resolve();
        } else {
          retry();
        }
      });
      req.on('error', retry);
      req.setTimeout(1000, () => {
        req.destroy();
        retry();
      });
    };
    const retry = () => {
      if (Date.now() - started > timeoutMs) {
        reject(new Error(`Timed out waiting for ${url}`));
      } else {
        setTimeout(check, 300);
      }
    };
    check();
  });
}

console.log('[Unicorn Dev] Building @unicorn/shared...');
const buildShared = spawnSync(npmCmd, ['--workspace=shared', 'run', 'build'], {
  cwd: rootDir,
  stdio: 'inherit',
  shell: isWin
});
if (buildShared.status !== 0) {
  process.exit(buildShared.status ?? 1);
}

console.log('[Unicorn Dev] Building @unicorn/electron...');
const buildElectron = spawnSync(npmCmd, ['--workspace=electron', 'run', 'build'], {
  cwd: rootDir,
  stdio: 'inherit',
  shell: isWin
});
if (buildElectron.status !== 0) {
  process.exit(buildElectron.status ?? 1);
}

const children = [];
function cleanup() {
  for (const ch of children) {
    if (!ch.killed) ch.kill();
  }
}
process.on('SIGINT', () => {
  cleanup();
  process.exit(0);
});
process.on('SIGTERM', () => {
  cleanup();
  process.exit(0);
});

const serverProc = spawn(npmCmd, ['--workspace=server', 'run', 'dev'], {
  cwd: rootDir,
  stdio: 'inherit',
  shell: isWin
});
children.push(serverProc);

const clientProc = spawn(npmCmd, ['--workspace=client', 'run', 'dev'], {
  cwd: rootDir,
  stdio: 'inherit',
  shell: isWin
});
children.push(clientProc);

await Promise.all([
  waitForUrl('http://127.0.0.1:3001/api/health'),
  waitForUrl('http://127.0.0.1:5173')
]);

console.log('[Unicorn Dev] Launching Electron desktop app...');
const electronProc = spawn(
  isWin ? 'npx.cmd' : 'npx',
  ['--workspace=electron', 'electron', '.'],
  {
    cwd: rootDir,
    env: { ...process.env, UNICORN_DEV_URL: 'http://127.0.0.1:5173' },
    stdio: 'inherit',
    shell: isWin
  }
);
children.push(electronProc);

electronProc.on('exit', () => {
  cleanup();
  process.exit(0);
});
