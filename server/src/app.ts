import http from 'node:http';
import path from 'node:path';
import fs from 'node:fs';
import express from 'express';
import cors from 'cors';
import { Server as SocketIOServer } from 'socket.io';
import type { ClientToServerEvents, PublicUser, ServerToClientEvents } from '@unicorn/shared';
import { UnicornDatabase } from './db.js';
import { LiveRoomManager } from './rooms.js';
import { createApiRouter } from './routes.js';
import { attachSocketHandlers } from './socket.js';

export interface UnicornServerOptions {
  port?: number;
  host?: string;
  dbPath: string;
  uploadDir: string;
  publicUrlFile?: string;
  clientDistDir?: string;
}

export function createUnicornApp(options: UnicornServerOptions) {
  const db = new UnicornDatabase(options.dbPath);
  const rooms = new LiveRoomManager();
  const app = express();
  const httpServer = http.createServer(app);

  const io = new SocketIOServer<
    ClientToServerEvents,
    ServerToClientEvents,
    Record<string, never>,
    { user: PublicUser }
  >(httpServer, {
    cors: {
      origin: true,
      credentials: true
    },
    maxHttpBufferSize: 10 * 1024 * 1024,
    perMessageDeflate: false,
    httpCompression: false,
    pingTimeout: 20000,
    pingInterval: 10000
  });

  const broadcasters = attachSocketHandlers(io, db, rooms, httpServer);

  let activePort = options.port ?? 3001;

  app.use(
    cors({
      origin: true,
      credentials: true
    })
  );
  app.use(express.json({ limit: '4mb' }));
  app.use('/uploads', express.static(options.uploadDir));

  app.use(
    '/api',
    createApiRouter({
      db,
      rooms,
      uploadDir: options.uploadDir,
      publicUrlFile: options.publicUrlFile,
      getPort: () => activePort,
      onUserUpdated: broadcasters.broadcastUserUpdated,
      onFriendUpdated: broadcasters.notifyFriendsUpdated,
      onServerUpdated: broadcasters.broadcastServerUpdated,
      onMessagePinned: broadcasters.broadcastMessagePinned,
      onMessageUnpinned: broadcasters.broadcastMessageUnpinned,
      onServerDeleted: broadcasters.broadcastServerDeleted
    })
  );

  if (options.clientDistDir && fs.existsSync(options.clientDistDir)) {
    app.use(express.static(options.clientDistDir));
    app.get('/{*splat}', (_req, res) => {
      res.sendFile(path.join(options.clientDistDir!, 'index.html'));
    });
  }

  async function start(): Promise<number> {
    await new Promise<void>((resolve, reject) => {
      httpServer.once('error', reject);
      httpServer.listen(options.port ?? 3001, options.host ?? '0.0.0.0', () => {
        httpServer.off('error', reject);
        const addr = httpServer.address();
        if (addr && typeof addr === 'object') {
          activePort = addr.port;
        }
        resolve();
      });
    });
    return activePort;
  }

  async function close(): Promise<void> {
    await new Promise<void>((resolve) => {
      io.close(() => {
        httpServer.close(() => {
          db.close();
          resolve();
        });
      });
    });
  }

  return {
    app,
    httpServer,
    io,
    db,
    rooms,
    start,
    close,
    getPort: () => activePort
  };
}
