import { setTimeout as sleep } from 'node:timers/promises';
import type { BrowserDownloadContext, BrowserLease, BrowserProvider, BrowserReleaseContext, BrowserRequest } from '@e2e-dev/web';
import { envValue } from './env.ts';
import { forget, prune, remember, remembered } from './ledger.ts';
import { notteSessions, type NotteSessionParams, type NotteSessions } from './client.ts';

const NOTTE_API_KEY = 'NOTTE_API_KEY';
const NOTTE_API_URL = 'NOTTE_API_URL';

const DOWNLOADS_DIR = '/tmp/session-downloads';

const DOWNLOAD_POLL_MS = 500;

const messageOf = (cause: unknown): string => (cause instanceof Error ? cause.message : String(cause));

function acquisitionFailure(unrecorded: unknown, cdpUrl: string | undefined): string {
  if (unrecorded !== undefined) return `could not be recorded for the run's sweep (${messageOf(unrecorded)})`;
  if (cdpUrl === undefined) return 'started without a CDP URL';
  return 'arrived after the request was cancelled';
}

const consoleUrl = (sessionId: string): string => `https://console.notte.cc/sessions/${sessionId}`;

/**
 * Notte's start-session body as it is: `solve_captchas`, `proxies`,
 * `browser_type`, `idle_timeout_minutes`, `max_duration_minutes`,
 * `viewport_width`, `viewport_height`, `profile`, `user_agent`, ...
 */
export type NotteOptions = NotteSessionParams;

/**
 * Notte cloud browsers for `web({ browser: notte() })`: a fresh session per
 * test attempt, started when the attempt starts and stopped when it ends.
 * The scope is always `attempt`: a Notte session owns its one browser
 * context and refuses `Target.createBrowserContext`, which a shared
 * per-worker browser needs to keep tests apart. When the run ends, `sweep`
 * stops the sessions of workers that died before they could, and Notte ends
 * any session the run itself left after `idle_timeout_minutes`.
 * `NOTTE_API_KEY` comes from the run's environment, and `NOTTE_API_URL`
 * when set.
 */
export function notte(options: NotteOptions = {}): BrowserProvider {
  const params = { ...options };
  const claimed = new Map<string, Set<string>>();
  const readDownload = async (lease: BrowserLease, file: string, context: BrowserDownloadContext): Promise<Uint8Array> => {
    const client = clientFor(context.env);
    let seen = claimed.get(lease.id);
    if (seen === undefined) {
      seen = new Set();
      claimed.set(lease.id, seen);
    }
    for (;;) {
      const next = (await client.downloads(lease.id, context.signal)).find((download) => !seen.has(download.id) && download.filename === context.suggestedFilename);
      if (next !== undefined) {
        seen.add(next.id);
        return client.readFile(lease.id, next.id, context.signal);
      }
      await sleep(DOWNLOAD_POLL_MS, undefined, { signal: context.signal }).catch(() => {
        throw new Error(`download ${file} never reached session ${lease.id}'s file storage`);
      });
    }
  };
  const clients = new Map<string, NotteSessions>();
  const clientFor = (env: BrowserRequest['env']): NotteSessions => {
    const apiKey = envValue(env, NOTTE_API_KEY);
    if (apiKey === undefined) throw new Error(`${NOTTE_API_KEY} is not set`);
    const baseUrl = envValue(env, NOTTE_API_URL);
    const key = `${baseUrl ?? ''}\n${apiKey}`;
    let client = clients.get(key);
    if (client === undefined) {
      client = notteSessions(apiKey, baseUrl);
      clients.set(key, client);
    }
    return client;
  };
  return {
    name: 'notte',
    scope: 'attempt',
    async acquire(request: BrowserRequest): Promise<BrowserLease> {
      const client = clientFor(request.env);
      request.signal.throwIfAborted();
      const session = await client.start(params);
      const unrecorded = await remember(request.runId, request.targetName, session.sessionId).then(
        () => undefined,
        (cause: unknown) => cause,
      );
      const { cdpUrl } = session;
      if (unrecorded !== undefined || cdpUrl === undefined || request.signal.aborted) {
        const why = acquisitionFailure(unrecorded, cdpUrl);
        const fallback = unrecorded === undefined ? "the run's sweep or Notte's idle_timeout_minutes ends it" : "Notte's idle_timeout_minutes ends it";
        const outcome = await client.stop(session.sessionId, AbortSignal.timeout(10_000)).then(
          async () => {
            if (unrecorded === undefined) await forget(request.runId, request.targetName, session.sessionId);
            return 'stopped';
          },
          (cause: unknown) => `stopping it failed, so ${fallback}: ${messageOf(cause)}`,
        );
        throw new Error(`session ${session.sessionId} ${why}; ${outcome}`);
      }
      request.log(envValue(request.env, NOTTE_API_URL) === undefined ? `session ${session.sessionId}, watch at ${consoleUrl(session.sessionId)}` : `session ${session.sessionId}`);
      return { id: session.sessionId, cdpEndpoint: cdpUrl };
    },
    async release(lease: BrowserLease, context: BrowserReleaseContext): Promise<void> {
      claimed.delete(lease.id);
      await clientFor(context.env).stop(lease.id, context.signal);
      await forget(context.runId, context.targetName, lease.id);
    },
    async sweep(context: BrowserReleaseContext): Promise<readonly string[]> {
      const open = await remembered(context.runId, context.targetName);
      if (open.length === 0) {
        await prune(context.runId, context.targetName);
        return [];
      }
      const client = clientFor(context.env);
      const { releaseEach } = await import('@e2e-dev/web');
      const { released, failed } = await releaseEach(open, (id) => client.stop(id, context.signal));
      const unstopped = new Set(failed.map(({ id }) => id));
      await Promise.all(open.filter((id) => !unstopped.has(id)).map((id) => forget(context.runId, context.targetName, id)));
      await prune(context.runId, context.targetName);
      if (failed.length > 0) {
        const notStopped = failed.map(({ id, reason }) => `${id} (${reason})`).join(', ');
        throw new Error(`stopped ${released.length === 0 ? 'none' : released.join(', ')}; could not stop ${notStopped}, so Notte ends it after idle_timeout_minutes`);
      }
      return released;
    },
    downloads: { dir: DOWNLOADS_DIR, read: readDownload },
  };
}
