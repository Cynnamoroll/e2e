import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { chmodSync, existsSync, mkdirSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { gunzipSync } from 'node:zlib';
import { EngineError, raceAbort } from '@e2e-dev/core/engine';
import { pinnedFfmpeg, type FfmpegDownload } from './browser-cache.ts';

type Env = Readonly<Record<string, string | undefined>>;

/** Build the error an engine reports when it cannot download ffmpeg, so each engine keeps its own documented error code. */
export type FfmpegInstallFailure = (message: string, cause: unknown) => Error;

const DOWNLOAD_TIMEOUT_MS = 300_000;

interface Probe {
  readonly controller: AbortController;
  readonly result: Promise<boolean>;
  waiters: number;
}

let probe: Probe | undefined;

function encodesVp9(signal: AbortSignal): Promise<boolean> {
  return new Promise((resolve) => {
    const child = spawn('ffmpeg', ['-hide_banner', '-encoders'], {
      signal: AbortSignal.any([signal, AbortSignal.timeout(10_000)]), killSignal: 'SIGKILL',
      stdio: ['ignore', 'pipe', 'ignore'], windowsHide: true,
    });
    const encoder = 'libvpx-vp9';
    let tail = '';
    let found = false;
    child.stdout.setEncoding('utf8').on('data', (chunk: string) => {
      if (found) return;
      const text = tail + chunk;
      found = text.includes(encoder);
      tail = text.slice(1 - encoder.length);
    });
    child.once('error', () => resolve(false));
    child.once('close', (code) => resolve(code === 0 && found));
  });
}

async function systemFfmpeg(signal: AbortSignal): Promise<boolean> {
  if (!probe) {
    const controller = new AbortController();
    probe = { controller, result: encodesVp9(controller.signal), waiters: 0 };
  }
  const active = probe;
  active.waiters++;
  try {
    return await raceAbort(active.result, signal, 'checking ffmpeg');
  } finally {
    if (--active.waiters === 0 && signal.aborted) {
      probe = undefined;
      active.controller.abort();
    }
  }
}

type Downloaded = { readonly executable: string } | { readonly failure: string; readonly cause: unknown };

interface Download {
  readonly controller: AbortController;
  readonly owners: Set<Ffmpeg>;
  readonly result: Promise<Downloaded>;
}

const downloads = new Map<string, Download>();

/** Find or download the VP9-capable ffmpeg that encodes video recordings. Callers share one PATH check and one download per cached build. */
export class Ffmpeg {
  private readonly lifetime = new AbortController();

  constructor(private readonly installFailure: FfmpegInstallFailure) {}

  /** Resolve the ffmpeg executable: `E2E_FFMPEG_PATH`, the cached pinned build, a VP9-capable `ffmpeg` on `PATH`, or a fresh download of the pinned build. */
  async ensure(env: Env, signal: AbortSignal): Promise<string> {
    signal.throwIfAborted();
    if (this.lifetime.signal.aborted) throw new EngineError('INVALID_STATE', 'the worker was disposed', { retryable: false });
    const configured = env['E2E_FFMPEG_PATH'];
    if (configured !== undefined && configured !== '') return configured;
    const { executable: cached, platform, download: pinned } = pinnedFfmpeg(env);
    if (existsSync(cached)) return cached;
    const active = AbortSignal.any([signal, this.lifetime.signal]);
    const available = await systemFfmpeg(active);
    active.throwIfAborted();
    if (available) return 'ffmpeg';
    if (pinned === undefined) {
      throw new EngineError('UNSUPPORTED_CAPABILITY', `recording video needs an ffmpeg with libvpx-vp9, and none is pinned for ${platform}: set E2E_FFMPEG_PATH`, { retryable: false });
    }
    let pending = downloads.get(cached);
    if (!pending) {
      const controller = new AbortController();
      const result = download(pinned, cached, controller.signal).finally(() => {
        if (downloads.get(cached)?.controller === controller) downloads.delete(cached);
      });
      pending = { controller, result, owners: new Set() };
      downloads.set(cached, pending);
    }
    pending.owners.add(this);
    const outcome = await raceAbort(pending.result, active, 'downloading ffmpeg');
    if ('executable' in outcome) return outcome.executable;
    throw this.installFailure(`downloading ffmpeg for video recording from ${pinned.url} failed: ${outcome.failure}; set E2E_FFMPEG_PATH to an ffmpeg with libvpx-vp9`, outcome.cause);
  }

  /** Cancel the downloads that only this instance still waits for, and refuse later calls. */
  dispose(): void {
    this.lifetime.abort();
    for (const [cached, pending] of downloads) {
      if (pending.owners.delete(this) && !pending.owners.size) {
        downloads.delete(cached);
        pending.controller.abort();
      }
    }
  }
}

const reason = (cause: unknown): string => cause instanceof Error ? cause.message : String(cause);

async function download({ url, sha256 }: FfmpegDownload, target: string, signal: AbortSignal): Promise<Downloaded> {
  const deadline = AbortSignal.timeout(DOWNLOAD_TIMEOUT_MS);
  let archive: Buffer;
  try {
    const response = await fetch(url, { signal: AbortSignal.any([signal, deadline]), redirect: 'follow' });
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    archive = Buffer.from(await response.arrayBuffer());
  } catch (cause) {
    if (deadline.aborted) return { failure: `it took longer than ${String(DOWNLOAD_TIMEOUT_MS / 1000)} seconds`, cause };
    return { failure: reason(cause), cause };
  }
  const actual = createHash('sha256').update(archive).digest('hex');
  if (actual !== sha256) return { failure: `its SHA-256 is ${actual}, not the pinned ${sha256}`, cause: undefined };
  const staged = `${target}.${process.pid}.tmp`;
  try {
    mkdirSync(path.dirname(target), { recursive: true });
    writeFileSync(staged, gunzipSync(archive));
    chmodSync(staged, 0o755);
    renameSync(staged, target);
  } catch (cause) {
    rmSync(staged, { force: true });
    if (!existsSync(target)) return { failure: reason(cause), cause };
  }
  return { executable: target };
}
