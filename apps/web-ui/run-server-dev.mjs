// Run from the workspace root so Cargo and the server see the usual .env.
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { watch } from 'node:fs';
import { createInterface } from 'node:readline';
import { createServer } from 'vite';
import react from '@vitejs/plugin-react';

const config = process.argv[2];
let backend, compiler, proxyOptions, vite;
let stopping = false;

async function startVite({ host, port, origin }) {
  const url = origin && new URL(origin);
  if (url && url.protocol !== 'https:') throw new Error('MEDIA_HUB_DEV_ORIGIN requires HTTPS');
  vite = await createServer({
    root: import.meta.dirname,
    clearScreen: false,
    mode: 'browser',
    plugins: [react()],
    server: {
      host,
      port,
      strictPort: true,
      cors: false,
      allowedHosts: url ? [url.hostname] : [],
      fs: { allow: [import.meta.dirname] },
      hmr: { path: '/__vite_hmr' },
      proxy: {
        '^/(api/|mcp(?:[/?]|$))': {
          ws: true,
          // Keep Host and Origin intact for browser login and event sockets.
          configure(_, options) { proxyOptions = options; },
          bypass() { if (!proxyOptions.target) return false; },
        },
      },
    },
  });
  await vite.listen();
  const bound = vite.httpServer.address();
  const address = bound.family === 'IPv6' ? `[${bound.address}]` : bound.address;
  console.log(`[dev] Listening on ${address}:${bound.port}`);
  console.log('[dev] Ready at ' + (url?.origin ?? vite.resolvedUrls.local[0] ?? vite.resolvedUrls.network[0]));
}

async function stopBackend() {
  if (!backend) return;
  const child = backend;
  backend = undefined;
  if (proxyOptions) proxyOptions.target = undefined;
  child.kill('SIGTERM');
  const timeout = setTimeout(() => child.kill('SIGKILL'), 5000);
  await once(child, 'exit');
  clearTimeout(timeout);
}

async function rebuild() {
  if (stopping) return;
  console.log('[dev] Building media-hub-server…');
  compiler = spawn('cargo', ['build', '--locked', '-p', 'media-hub-server', '--message-format=json-render-diagnostics'],
    { stdio: ['ignore', 'pipe', 'inherit'] });
  const done = once(compiler, 'exit');
  let executable;
  for await (const line of createInterface({ input: compiler.stdout })) {
    const message = JSON.parse(line);
    if (message.target?.name === 'media-hub-server' && message.executable) executable = message.executable;
  }
  const [code] = await done;
  compiler = undefined;
  if (stopping) return;
  if (code !== 0 || !executable) {
    console.error('[dev] Build failed. Waiting for a Rust edit to retry.');
    return;
  }
  await stopBackend();
  if (stopping) return;
  const child = spawn(executable, [config, '--dev-api'], { stdio: ['ignore', 'pipe', 'inherit'] });
  backend = child;
  child.on('exit', () => {
    if (child !== backend) return;
    backend = undefined;
    if (proxyOptions) proxyOptions.target = undefined;
    console.error('[dev] Server stopped unexpectedly.');
    process.exitCode = 1;
    void shutdown();
  });

  // Rust resolves the same private config and .env as the regular server.
  for await (const line of createInterface({ input: child.stdout })) {
    if (child !== backend) return;
    const settings = JSON.parse(line);
    if (!vite) await startVite(settings);
    if (stopping) return vite.close();
    proxyOptions.target = settings.target;
    console.log('[dev] API ready');
    break;
  }
}

// Coalesce editor saves and serialize rebuilds, including edits during compilation.
let pending, builds = Promise.resolve();
function schedule() {
  clearTimeout(pending);
  pending = setTimeout(() => {
    builds = builds.then(rebuild).catch(error => {
      console.error(error);
      process.exitCode = 1;
      void shutdown();
    });
  }, 250);
}
const watchers = [
  watch('crates', { recursive: true }, (_, name) => {
    if (name && /\.(rs|sql|toml)$/.test(name)) schedule();
  }),
  watch('.', (_, name) => {
    if (name === 'Cargo.toml' || name === 'Cargo.lock') schedule();
  }),
];

async function shutdown() {
  if (stopping) return;
  stopping = true;
  clearTimeout(pending);
  for (const watcher of watchers) watcher.close();
  compiler?.kill('SIGTERM');
  await Promise.all([stopBackend(), vite?.close()]);
}
process.once('SIGINT', shutdown);
process.once('SIGTERM', shutdown);
process.on('exit', () => {
  compiler?.kill('SIGTERM');
  backend?.kill('SIGTERM');
});
schedule();
