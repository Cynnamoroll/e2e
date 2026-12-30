import { describe, expect, it } from 'vitest';
import type { Session } from '@e2e-dev/dom/cdp';
import { CdpRequestFeed } from '../../src/chromium/request-tracker.ts';
import {
  compileTrackPattern,
  createRequestTracker,
  RequestTrackerHub,
  trackPatternLabel,
  type TrackedResponseSource,
} from '../../src/request-tracker.ts';
import { BackgroundHandlers } from '../../src/support.ts';
import { testStep, type RecordedStep } from '../helpers/harness.ts';

function cdpTab(): { readonly session: Session; readonly emit: (event: string, params: object) => void } {
  const listeners = new Map<string, ((params: object) => void)[]>();
  const session = {
    on: (event: string, handler: (params: object) => void) => void listeners.set(event, [...listeners.get(event) ?? [], handler]),
    onDetach: () => () => undefined,
  };
  return {
    session: session as unknown as Session,
    emit: (event, params) => { for (const handler of listeners.get(event) ?? []) handler(params); },
  };
}

function sent(hub: RequestTrackerHub, url: string, method = 'GET'): object {
  const key = {};
  hub.request(key, { request: { url, method, headers: {} }, resourceType: 'fetch', startedAt: new Date().toISOString() });
  return key;
}

function answer(
  url: string,
  status = 200,
  options: { readonly read?: () => Promise<Buffer>; readonly headers?: Record<string, string> } = {},
): TrackedResponseSource {
  return {
    url,
    status,
    statusText: '',
    headers: options.headers ?? { 'content-length': '0' },
    durationMs: 1,
    capture: async () => ({}),
    read: options.read ?? (async () => Buffer.alloc(0)),
  };
}

function settled(hub: RequestTrackerHub, url: string, options?: Parameters<typeof answer>[2]): void {
  hub.response(sent(hub, url), answer(url, 200, options));
}

describe('RequestTrackerHub & createRequestTracker', () => {
  it('binds request sources lazily, once, and only while a tracker is active', async () => {
    const hub = new RequestTrackerHub(new BackgroundHandlers());
    const step = testStep();
    const bound: string[] = [];

    hub.addSource(() => bound.push('first'));
    expect(bound).toEqual([]);

    const tracker = createRequestTracker(hub, step, { matches: () => true, label: '"**/*"' }, { captureBodies: false });
    expect(bound).toEqual(['first']);

    const secondTracker = createRequestTracker(hub, step, { matches: () => true, label: '"**/*"' }, { captureBodies: false });
    expect(bound).toEqual(['first']);

    hub.addSource(() => bound.push('replacement'));
    expect(bound).toEqual(['first', 'replacement']);

    await tracker.stop();
    await secondTracker.stop();
    hub.addSource(() => bound.push('after stop'));
    const removed = hub.addSource(() => bound.push('closed'));
    removed();
    expect(bound).toEqual(['first', 'replacement']);
    createRequestTracker(hub, step, { matches: () => true, label: '"**/*"' }, { captureBodies: false });
    expect(bound).toEqual(['first', 'replacement', 'after stop']);
  });

  it('keeps exact counts past the 2,000-entry retention cap and fails waitFor explicitly on overflow', async () => {
    const handlers = new BackgroundHandlers();
    const hub = new RequestTrackerHub(handlers);
    const step = testStep();

    const tracker = createRequestTracker(
      hub,
      step,
      { matches: (req) => req.url.includes('/api/'), label: '"**/api/*"' },
      { captureBodies: false },
    );

    const emitSettled = (index: number): void => settled(hub, `http://localhost/api/item/${index}`);

    for (let i = 1; i <= 2_000; i += 1) emitSettled(i);
    expect(tracker.count).toBe(2_000);
    expect(tracker.requests()).toHaveLength(2_000);

    const waitStarted = Date.now();
    const overflowWait = tracker.waitFor((entry) => entry.url.endsWith('/2001'), { timeout: 2_000 });
    emitSettled(2_001);

    await expect(overflowWait).rejects.toMatchObject({
      code: 'ACTION_FAILED',
      message: expect.stringContaining('2000-request limit'),
    });
    expect(Date.now() - waitStarted).toBeLessThan(500);

    expect(tracker.count).toBe(2_001);
    expect(tracker.requests()).toHaveLength(2_000);
    await expect(tracker.waitFor((entry) => entry.url.endsWith('/never'), { timeout: 50 })).rejects.toMatchObject({
      message: expect.stringContaining('2001 requests (2000 retained; 1 dropped'),
    });

    tracker.clear();
    expect(tracker.count).toBe(0);
    expect(tracker.requests()).toHaveLength(0);
    emitSettled(2_002);
    expect(tracker.count).toBe(1);
    expect((await tracker.waitFor()).url).toBe('http://localhost/api/item/2002');
  });

  it('scopes predicate body reads to waitFor without recording independent body steps', async () => {
    const handlers = new BackgroundHandlers();
    const hub = new RequestTrackerHub(handlers);
    const steps: RecordedStep[] = [];
    const step = testStep(steps);

    const tracker = createRequestTracker(
      hub,
      step,
      { matches: () => true, label: '"**/*"' },
      { captureBodies: false },
    );

    const json = { 'content-type': 'application/json' };
    settled(hub, 'http://localhost/api/slow', { headers: json, read: () => new Promise<Buffer>(() => undefined) });
    settled(hub, 'http://localhost/api/fast', { headers: json, read: async () => Buffer.from('{"ok":true}') });

    const matched = await tracker.waitFor(async (entry) => {
      const data = await entry.response?.json<{ ok?: boolean }>();
      return data?.ok === true;
    }, { timeout: 1_000 });

    expect(matched.url).toBe('http://localhost/api/fast');
    expect(steps.map((s) => s.name)).toEqual(['context.trackRequests.waitFor']);

    expect(await matched.response!.json<{ ok: boolean }>()).toEqual({ ok: true });
    expect(steps.map((s) => s.name)).toEqual(['context.trackRequests.waitFor', 'context.trackRequests.body']);
  });

  it('does not consume a candidate when its predicate resolves after the waitFor deadline expired', async () => {
    const handlers = new BackgroundHandlers();
    const hub = new RequestTrackerHub(handlers);
    const step = testStep();

    const tracker = createRequestTracker(
      hub,
      step,
      { matches: () => true, label: '"**/*"' },
      { captureBodies: false },
    );

    settled(hub, 'http://localhost/api/slow-pred');

    await expect(
      tracker.waitFor(() => {
        const end = Date.now() + 50;
        while (Date.now() < end) {
        }
        return true;
      }, { timeout: 25 }),
    ).rejects.toMatchObject({ code: 'ACTION_FAILED', message: expect.stringContaining('exceeded its timeout') });

    const next = await tracker.waitFor({ timeout: 500 });
    expect(next.url).toBe('http://localhost/api/slow-pred');
  });

  it('masks query and fragment values in tracker pattern labels while preserving exact matching', async () => {
    expect(trackPatternLabel('https://app.test/download?sig=super-secret#frag')).toBe('"https://app.test/download?…#…"');
    expect(trackPatternLabel({ method: 'post', url: '**/api/auth?token=abc123' })).toBe('POST "**/api/auth?…"');
    expect(trackPatternLabel(/\/api\/auth\?token=super-secret/)).toBe('RegExp');
    expect(trackPatternLabel({ method: 'post', url: /\/api\/auth\?token=super-secret/ })).toBe('POST RegExp');

    const compiled = compileTrackPattern('**/api/auth?token=signed-secret', () => 'http://localhost/');
    expect(compiled.label).toBe('"**/api/auth?…"');
    expect(compiled.label).not.toContain('signed-secret');
    expect(compiled.matches({ url: 'http://localhost/api/auth?token=signed-secret', method: 'GET', headers: {} })).toBe(true);
    expect(compiled.matches({ url: 'http://localhost/api/auth?token=other', method: 'GET', headers: {} })).toBe(false);

    const compiledRegex = compileTrackPattern({ method: 'POST', url: /token=regex-secret/ }, () => 'http://localhost/');
    expect(compiledRegex.label).toBe('POST RegExp');
    expect(compiledRegex.label).not.toContain('regex-secret');
    expect(compiledRegex.matches({ url: 'http://localhost/api?token=regex-secret', method: 'POST', headers: {} })).toBe(true);
    expect(compiledRegex.matches({ url: 'http://localhost/api?token=other', method: 'POST', headers: {} })).toBe(false);

    const handlers = new BackgroundHandlers();
    const hub = new RequestTrackerHub(handlers);
    const step = testStep();
    const tracker = createRequestTracker(hub, step, compiled, { captureBodies: false });
    settled(hub, 'http://localhost/api/auth?token=other-secret');

    const failure = tracker.waitFor({ timeout: 40 });
    await expect(failure).rejects.toMatchObject({ code: 'ACTION_FAILED', message: expect.not.stringContaining('signed-secret') });
    await expect(failure).rejects.toMatchObject({ message: expect.not.stringContaining('other-secret') });
  });

  it('rejects a waitFor predicate on hub disposal even after tracker.stop() detached the sink', async () => {
    const handlers = new BackgroundHandlers();
    const hub = new RequestTrackerHub(handlers);
    const step = testStep();

    const tracker = createRequestTracker(
      hub,
      step,
      { matches: () => true, label: '"**/*"' },
      { captureBodies: false },
    );

    settled(hub, 'http://localhost/api/stopped-then-disposed');

    let entered!: () => void;
    let release!: () => void;
    const predicateEntered = new Promise<void>((resolve) => { entered = resolve; });
    const predicateGate = new Promise<void>((resolve) => { release = resolve; });

    const waiting = tracker.waitFor(async () => {
      entered();
      await predicateGate;
      return true;
    }, { timeout: 2_000 });

    await predicateEntered;
    await tracker.stop();

    const rejection = expect(waiting).rejects.toMatchObject({
      code: 'ACTION_FAILED',
      message: expect.stringContaining('browser context was closed'),
    });
    const startedAt = Date.now();
    hub.dispose();
    await rejection;
    expect(Date.now() - startedAt).toBeLessThan(500);

    release();
    await Promise.resolve();
    await Promise.resolve();
  });

  it('keeps a stopped tracker waiting for a request that started before stop() and is still being admitted', async () => {
    const hub = new RequestTrackerHub(new BackgroundHandlers());
    const tracker = createRequestTracker(hub, testStep(), { matches: () => true, label: '"**/*"' }, { captureBodies: false });
    let admit!: () => void;
    const ready = new Promise<void>((resolve) => { admit = resolve; });
    hub.request({}, { request: { url: 'http://localhost/api/blob', method: 'POST', headers: {} }, resourceType: 'fetch', startedAt: new Date().toISOString() }, ready);

    const waiting = tracker.waitFor({ stage: 'request', timeout: 2_000 });
    await tracker.stop();
    admit();

    await expect(waiting).resolves.toMatchObject({ url: 'http://localhost/api/blob', state: 'pending' });
  });

  it('does not read the body when a losing predicate resumes after waitFor settled', async () => {
    const handlers = new BackgroundHandlers();
    const hub = new RequestTrackerHub(handlers);
    const step = testStep();

    const tracker = createRequestTracker(
      hub,
      step,
      { matches: () => true, label: '"**/*"' },
      { captureBodies: false },
    );

    let loserBodyCalls = 0;
    const text = { 'content-type': 'text/plain' };
    settled(hub, 'http://localhost/api/loser', {
      headers: text,
      read: async () => {
        loserBodyCalls += 1;
        return Buffer.from('loser');
      },
    });
    settled(hub, 'http://localhost/api/winner', { headers: text, read: async () => Buffer.from('winner') });

    let releaseLoser!: () => void;
    const loserGate = new Promise<void>((resolve) => { releaseLoser = resolve; });
    let loserReadError: unknown;
    let loserFinished!: () => void;
    const loserDone = new Promise<void>((resolve) => { loserFinished = resolve; });

    const matched = await tracker.waitFor(async (entry) => {
      if (entry.url.endsWith('/loser')) {
        await loserGate;
        try {
          await entry.response?.text();
        } catch (cause) {
          loserReadError = cause;
        } finally {
          loserFinished();
        }
        return false;
      }
      return (await entry.response?.text()) === 'winner';
    }, { timeout: 1_000 });

    expect(matched.url).toBe('http://localhost/api/winner');
    releaseLoser();
    await loserDone;
    expect(loserBodyCalls).toBe(0);
    expect(loserReadError).toMatchObject({ code: 'CANCELLED' });
  });

  it('shares a lazy body read but keeps its bytes only within the per-body limit', async () => {
    const hub = new RequestTrackerHub(new BackgroundHandlers());
    const tracker = createRequestTracker(hub, testStep(), { matches: () => true, label: '"**/*"' }, { captureBodies: false });
    const reads = { small: 0, large: 0 };
    const text = { 'content-type': 'text/plain' };
    settled(hub, 'http://localhost/api/small', { headers: text, read: async () => { reads.small += 1; return Buffer.from('small'); } });
    settled(hub, 'http://localhost/api/large', {
      headers: text,
      read: async () => {
        reads.large += 1;
        return Buffer.alloc(600 * 1024, 0x78);
      },
    });
    const [small, large] = tracker.requests();

    await Promise.all([small!.response!.text(), small!.response!.text(), large!.response!.body(), large!.response!.body()]);
    expect(reads).toEqual({ small: 1, large: 1 });

    await expect(small!.response!.text()).resolves.toBe('small');
    expect((await large!.response!.body()).byteLength).toBe(600 * 1024);
    expect(reads).toEqual({ small: 1, large: 2 });
  });

  it('reads the body of a response that declares Content-Length: 0', async () => {
    const hub = new RequestTrackerHub(new BackgroundHandlers());
    const tracker = createRequestTracker(hub, testStep(), { matches: () => true, label: '"**/*"' }, { captureBodies: true });
    settled(hub, 'http://localhost/api/replaced', { headers: { 'content-length': '0' }, read: async () => Buffer.from('from the worker') });

    await expect(tracker.requests()[0]!.response!.text()).resolves.toBe('from the worker');
  });

  it('unsubscribes a throwing filter even when stop() and await using reject with its pending failure', async () => {
    let pending: unknown;
    const hub = new RequestTrackerHub(new BackgroundHandlers((error) => { pending = error; }));
    const baseStep = testStep();
    const step: typeof baseStep = (options, run) => baseStep(options, (stepCall, ...args) => {
      if (pending !== undefined) {
        const error = pending;
        pending = undefined;
        throw error;
      }
      return run(stepCall, ...args);
    });
    let calls = 0;
    const throwing = { matches: () => { calls += 1; throw new Error('filter boom'); }, label: 'predicate' };

    const stopped = createRequestTracker(hub, step, throwing, { captureBodies: false });
    sent(hub, 'http://localhost/api/first');
    await expect(stopped.stop()).rejects.toThrow('filter boom');

    let scopedCount: number | undefined;
    const disposeFailure = await (async () => {
      await using scoped = createRequestTracker(hub, step, throwing, { captureBodies: false });
      sent(hub, 'http://localhost/api/second');
      scopedCount = scoped.count;
    })().catch((cause: unknown) => cause);
    expect(scopedCount).toBe(0);
    expect(disposeFailure).toMatchObject({ message: expect.stringContaining('filter boom') });

    expect(calls).toBe(2);
    expect(hub.active).toBe(false);
    sent(hub, 'http://localhost/api/third');
    expect(calls).toBe(2);
  });

  it('keeps signed query and fragment values out of an invalid URL glob error', () => {
    let failure: unknown;
    try {
      compileTrackPattern('**/download/{file?sig=secret#frag', () => 'http://localhost/');
    } catch (cause) {
      failure = cause;
    }
    expect(failure).toMatchObject({ code: 'INVALID_ARGUMENT', message: expect.stringContaining("unmatched '{'") });
    expect((failure as Error).message).not.toContain('sig=secret');
    expect((failure as Error).message).not.toContain('#frag');
  });

  it('settles Chromium beacons whose response headers arrive before the request event', () => {
    const hub = new RequestTrackerHub(new BackgroundHandlers());
    const tab = cdpTab();
    new CdpRequestFeed(hub).watch(tab.session, () => false, () => undefined);
    const tracker = createRequestTracker(hub, testStep(), { matches: () => true, label: '"**/*"' }, { captureBodies: false });
    const announce = (requestId: string, url: string, redirectResponse?: object): void => tab.emit('Network.requestWillBeSent', {
      requestId,
      request: { url, method: 'POST', headers: {}, hasPostData: true, postData: 'x' },
      ...(redirectResponse === undefined ? {} : { redirectResponse }),
      type: 'Ping',
      timestamp: 1,
      wallTime: 1,
      initiator: { type: 'script' },
      frameId: 'main',
      loaderId: 'first',
    });

    tab.emit('Network.responseReceivedExtraInfo', { requestId: 'early', statusCode: 200, headers: { 'X-Started': 'early' } });
    announce('early', 'http://localhost/api/started');
    tab.emit('Network.responseReceivedExtraInfo', { requestId: 'redirected', statusCode: 307, headers: { Location: '/api/landed' } });
    announce('redirected', 'http://localhost/api/landed', { url: 'http://localhost/api/moved', status: 307, statusText: '', headers: {} });
    tab.emit('Network.responseReceivedExtraInfo', { requestId: 'redirected', statusCode: 200, headers: { 'X-Started': 'landed' } });
    tab.emit('Page.frameNavigated', { frame: { id: 'main', loaderId: 'second' } });

    expect(tracker.requests().map(({ url, state, response }) => ({ url, state, status: response?.status, started: response?.headers['x-started'] }))).toEqual([
      { url: 'http://localhost/api/started', state: 'responded', status: 200, started: 'early' },
      { url: 'http://localhost/api/landed', state: 'responded', status: 200, started: 'landed' },
    ]);
  });
});
