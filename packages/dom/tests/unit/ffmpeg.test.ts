import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

class InstallFailed extends Error {}

let dir: string;

async function freshFfmpeg() {
  vi.resetModules();
  const { Ffmpeg } = await import('../../src/ffmpeg.ts');
  return new Ffmpeg((message, cause) => new InstallFailed(message, { cause }));
}

async function fakeOnPath(script: string): Promise<string> {
  const executable = path.join(dir, 'ffmpeg');
  await writeFile(executable, `#!/bin/sh\necho probe >> "$0.log"\n${script}\n`, { mode: 0o755 });
  vi.stubEnv('PATH', dir + path.delimiter + process.env['PATH']);
  return `${executable}.log`;
}

function noFfmpegOnPath(): void {
  vi.stubEnv('PATH', dir);
}

function hangingFetch(): (AbortSignal | undefined)[] {
  const transfers: (AbortSignal | undefined)[] = [];
  vi.stubGlobal('fetch', async (_url: string, init?: { signal?: AbortSignal }) => {
    const signal = init?.signal;
    transfers.push(signal);
    return await new Promise<Response>((_resolve, reject) => {
      signal?.addEventListener('abort', () => reject(signal.reason), { once: true });
    });
  });
  return transfers;
}

beforeEach(async () => {
  dir = await mkdtemp(path.join(tmpdir(), 'e2e-dom-ffmpeg-'));
});

afterEach(async () => {
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  await rm(dir, { recursive: true, force: true });
});

describe('Ffmpeg', () => {
  it.skipIf(process.platform === 'win32')('shares an async PATH check and lets one caller cancel independently', async () => {
    const binaries = await freshFfmpeg();
    const log = await fakeOnPath('sleep 0.2\necho libvpx-vp9');
    const env = { E2E_BROWSERS_PATH: dir };
    try {
      const cancelled = new AbortController();
      const first = binaries.ensure(env, cancelled.signal);
      const second = binaries.ensure(env, new AbortController().signal);
      setImmediate(() => cancelled.abort());
      await expect(first).rejects.toMatchObject({ code: 'CANCELLED' });
      expect(await second).toBe('ffmpeg');
      expect(await binaries.ensure(env, new AbortController().signal)).toBe('ffmpeg');
      expect(await readFile(log, 'utf8')).toBe('probe\n');
    } finally {
      binaries.dispose();
    }
  });

  it.skipIf(process.platform === 'win32')('checks the PATH once, and reports each failed download through the engine error', async () => {
    const binaries = await freshFfmpeg();
    const log = await fakeOnPath('exit 0');
    vi.stubGlobal('fetch', async () => new Response('', { status: 500 }));
    const env = { E2E_BROWSERS_PATH: dir };
    for (let attempt = 0; attempt < 2; attempt += 1) {
      const failure: unknown = await binaries.ensure(env, new AbortController().signal).catch((cause: unknown) => cause);
      expect(failure).toBeInstanceOf(InstallFailed);
      expect(failure).toMatchObject({ message: expect.stringContaining('HTTP 500') });
    }
    expect(await readFile(log, 'utf8')).toBe('probe\n');
  });

  it('keeps a shared download running when one caller cancels', async () => {
    const binaries = await freshFfmpeg();
    noFfmpegOnPath();
    const transfers = hangingFetch();
    const env = { E2E_BROWSERS_PATH: dir };
    const cancelled = new AbortController();
    const first = binaries.ensure(env, cancelled.signal).catch((cause: unknown) => cause);
    const second = binaries.ensure(env, new AbortController().signal).catch((cause: unknown) => cause);
    await vi.waitFor(() => expect(transfers).toHaveLength(1));
    cancelled.abort();
    expect(await first).toMatchObject({ code: 'CANCELLED' });
    expect(transfers).toHaveLength(1);
    expect(transfers[0]?.aborted).toBe(false);
    binaries.dispose();
    expect(await second).toMatchObject({ code: 'CANCELLED' });
    expect(transfers[0]?.aborted).toBe(true);
  });

  it('fails a download that outlives its 5 minute deadline, so the next caller starts a fresh one', async () => {
    const binaries = await freshFfmpeg();
    noFfmpegOnPath();
    const deadlines: AbortController[] = [];
    const timeout = AbortSignal.timeout.bind(AbortSignal);
    vi.spyOn(AbortSignal, 'timeout').mockImplementation((ms) => {
      if (ms !== 300_000) return timeout(ms);
      const deadline = new AbortController();
      deadlines.push(deadline);
      return deadline.signal;
    });
    const transfers = hangingFetch();
    const env = { E2E_BROWSERS_PATH: dir };
    try {
      const stalled = [0, 1].map(() => binaries.ensure(env, new AbortController().signal).catch((cause: unknown) => cause));
      await vi.waitFor(() => expect(transfers).toHaveLength(1));
      deadlines[0]?.abort(new DOMException('The operation was aborted due to timeout', 'TimeoutError'));
      for (const failure of await Promise.all(stalled)) {
        expect(failure).toBeInstanceOf(InstallFailed);
        expect(failure).toMatchObject({ message: expect.stringContaining('took longer than 300 seconds') });
      }

      const retry = binaries.ensure(env, new AbortController().signal).catch((cause: unknown) => cause);
      await vi.waitFor(() => expect(transfers).toHaveLength(2));
      expect(transfers[1]?.aborted).toBe(false);
      deadlines[1]?.abort(new DOMException('The operation was aborted due to timeout', 'TimeoutError'));
      expect(await retry).toBeInstanceOf(InstallFailed);
    } finally {
      binaries.dispose();
    }
  });
});
