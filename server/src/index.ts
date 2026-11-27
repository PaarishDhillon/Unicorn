import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { DEFAULT_SERVER_PORT } from '@nexus/shared';
import { createNexusApp } from './app.js';
import { getServerNetworkInfo } from './network.js';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const serverRoot = path.resolve(__dirname, '..');
const repoRoot = path.resolve(serverRoot, '..');

const port = Number(process.env.NEXUS_PORT ?? process.env.PORT ?? DEFAULT_SERVER_PORT);
const dataDir = process.env.NEXUS_DATA_DIR ?? path.join(serverRoot, 'data');
const dbPath = path.join(dataDir, 'nexus.db');
const uploadDir = path.join(dataDir, 'uploads');
const publicUrlFile = path.join(dataDir, 'public-url.txt');
const clientDistDir = path.join(repoRoot, 'client', 'dist');

const nexus = createNexusApp({
  port,
  host: process.env.NEXUS_HOST ?? '0.0.0.0',
  dbPath,
  uploadDir,
  publicUrlFile,
  clientDistDir
});

nexus
  .start()
  .then((boundPort) => {
    const info = getServerNetworkInfo(boundPort, publicUrlFile);
    console.log(`[Nexus Server] Listening on port ${boundPort}`);
    for (const entry of info.urls) {
      console.log(`  - ${entry.label}: ${entry.url}`);
    }
  })
  .catch((err) => {
    console.error('[Nexus Server] Failed to start:', err);
    process.exit(1);
  });

for (const sig of ['SIGINT', 'SIGTERM'] as const) {
  process.on(sig, () => {
    nexus.close().then(() => process.exit(0));
  });
}
