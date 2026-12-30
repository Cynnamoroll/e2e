import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { InfrastructureError } from '@e2e-dev/core/engine';
import { afterAll, describe, expect, it, vi } from 'vitest';
import { ensureFfmpeg } from '../../src/ffmpeg.ts';

const cache = mkdtempSync(path.join(tmpdir(), 'e2e-electron-ffmpeg-'));
afterAll(() => {
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
  rmSync(cache, { recursive: true, force: true });
});

describe('ensureFfmpeg', () => {
  it('fails a download that failed with ELECTRON_INSTALL_FAILED', async () => {
    vi.stubEnv('PATH', cache);
    vi.stubGlobal('fetch', async () => new Response('', { status: 500 }));
    const failure: unknown = await ensureFfmpeg({ E2E_BROWSERS_PATH: cache }, new AbortController().signal).catch((cause: unknown) => cause);
    expect(failure).toBeInstanceOf(InfrastructureError);
    expect(failure).toMatchObject({ code: 'ELECTRON_INSTALL_FAILED', message: expect.stringContaining('HTTP 500') });
  });
});
