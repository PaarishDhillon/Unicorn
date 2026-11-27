import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { DEFAULT_SERVER_PORT } from '@unicorn/shared';
import { createUnicornApp } from './app.js';
import { getServerNetworkInfo } from './network.js';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const serverRoot = path.resolve(__dirname, '..');
const repoRoot = path.resolve(serverRoot, '..');

const port = Number(
  process.env.UNICORN_PORT ?? process.env.NEXUS_PORT ?? process.env.PORT ?? DEFAULT_SERVER_PORT
);
const dataDir =
  process.env.UNICORN_DATA_DIR ?? process.env.NEXUS_DATA_DIR ?? path.join(serverRoot, 'data');

const unicornDbPath = path.join(dataDir, 'unicorn.db');
const legacyDbPath = path.join(dataDir, 'nexus.db');
const dbPath =
  !fs.existsSync(unicornDbPath) && fs.existsSync(legacyDbPath) ? legacyDbPath : unicornDbPath;

const uploadDir = path.join(dataDir, 'uploads');
const publicUrlFile = path.join(dataDir, 'public-url.txt');
const clientDistDir = path.join(repoRoot, 'client', 'dist');

const appInstance = createUnicornApp({
  port,
  host: process.env.UNICORN_HOST ?? process.env.NEXUS_HOST ?? '0.0.0.0',
  dbPath,
  uploadDir,
  publicUrlFile,
  clientDistDir
});

appInstance
  .start()
  .then((boundPort) => {
    const info = getServerNetworkInfo(boundPort, publicUrlFile);
    console.log(`[Unicorn Server] Listening on port ${boundPort}`);
    for (const entry of info.urls) {
      console.log(`  - ${entry.label}: ${entry.url}`);
    }
  })
  .catch((err) => {
    console.error('[Unicorn Server] Failed to start:', err);
    process.exit(1);
  });

for (const sig of ['SIGINT', 'SIGTERM'] as const) {
  process.on(sig, () => {
    appInstance.close().then(() => process.exit(0));
  });
}
