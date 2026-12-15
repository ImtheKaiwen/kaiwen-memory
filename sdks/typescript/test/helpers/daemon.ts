// REAL daemon fixture: a temp vault, the prebuilt binary, a free loopback port; ALWAYS stopped in teardown.
// Synthetic data only. Never touches the user's real vault: KAIWEN_MEMORY_DIR and KAIWEN_ANCHOR_DIR point into a temp dir.
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { KaiwenMemory } from '../../src/index.js';

export const DAEMON_BIN = process.env['KAIWEN_MEMORY_BIN'] ?? 'C:/dev/active/kaiwen-ai/_sdk-test-bin/kaiwen-memory.exe';

export function freePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const s = createServer();
    s.once('error', reject);
    s.listen(0, '127.0.0.1', () => {
      const port = (s.address() as { port: number }).port;
      s.close(() => resolve(port));
    });
  });
}

export interface Daemon {
  readonly baseUrl: string;
  readonly port: number;
  readonly vaultDir: string;
  readonly ownerToken: string;
  readonly tokenFile: string;
  /** A client authenticated as the vault's initial owner (administrator). */
  owner(extra?: Partial<ConstructorParameters<typeof KaiwenMemory>[0]>): KaiwenMemory;
  client(token: string | undefined, extra?: Partial<ConstructorParameters<typeof KaiwenMemory>[0]>): KaiwenMemory;
  /** `<bin> stop` (idempotent). */
  stop(): void;
  /** stop + delete the temp dir. */
  dispose(): void;
}

const live = new Set<Daemon>();

function pidAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

export async function startDaemon(): Promise<Daemon> {
  if (!existsSync(DAEMON_BIN)) throw new Error(`daemon binary not found: ${DAEMON_BIN} (set KAIWEN_MEMORY_BIN)`);
  const root = mkdtempSync(join(tmpdir(), 'kaiwen-sdk-ts-'));
  const vaultDir = join(root, 'vault');
  const anchorDir = join(root, 'anchor');
  mkdirSync(vaultDir);
  mkdirSync(anchorDir);
  const env = { ...process.env, KAIWEN_MEMORY_DIR: vaultDir, KAIWEN_ANCHOR_DIR: anchorDir };
  delete (env as Record<string, string | undefined>)['KAIWEN_MEMORY_TOKEN'];
  const run = (...args: string[]) => execFileSync(DAEMON_BIN, args, { env, encoding: 'utf8', timeout: 60_000, windowsHide: true });

  const init = JSON.parse(run('init', '--json')) as { token_file: string };
  const ownerToken = readFileSync(init.token_file, 'utf8').trim();
  const port = await freePort();
  let stopped = false;
  const d: Daemon = {
    baseUrl: `http://127.0.0.1:${port}`,
    port,
    vaultDir,
    ownerToken,
    tokenFile: init.token_file,
    owner: (extra) => new KaiwenMemory({ baseUrl: d.baseUrl, token: ownerToken, retry: { baseDelayMs: 10, maxDelayMs: 50 }, ...extra }),
    client: (token, extra) => new KaiwenMemory({ baseUrl: d.baseUrl, ...(token !== undefined ? { token } : {}), retry: { baseDelayMs: 10, maxDelayMs: 50 }, ...extra }),
    stop() {
      if (stopped) return;
      stopped = true;
      let pid: number | undefined;
      try {
        pid = (JSON.parse(readFileSync(join(vaultDir, 'runtime.json'), 'utf8')) as { pid: number }).pid;
      } catch {
        /* never started or already gone */
      }
      spawnSync(DAEMON_BIN, ['stop'], { env, timeout: 30_000, windowsHide: true });
      if (pid !== undefined && pidAlive(pid)) {
        // `stop` did not finish it: kill exactly the pid this fixture started
        for (let i = 0; i < 20 && pidAlive(pid); i++) Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 100);
        if (pidAlive(pid)) {
          try {
            process.kill(pid);
          } catch {
            /* gone */
          }
        }
      }
    },
    dispose() {
      d.stop();
      live.delete(d);
      for (let i = 0; i < 10; i++) {
        try {
          rmSync(root, { recursive: true, force: true });
          return;
        } catch {
          Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 200);
        }
      }
    },
  };
  live.add(d);
  try {
    run('start', '--port', String(port));
    const probe = d.client(undefined, { retry: false });
    for (let i = 0; ; i++) {
      try {
        await probe.health();
        break;
      } catch (e) {
        if (i > 100) throw e;
        await new Promise((r) => setTimeout(r, 100));
      }
    }
  } catch (e) {
    d.dispose();
    throw e;
  }
  return d;
}

// last line of defence: never leave a daemon running if a test run dies
process.on('exit', () => {
  for (const d of live) d.stop();
});
