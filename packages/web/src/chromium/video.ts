import { mkdirSync, openAsBlob, rmSync, statSync } from 'node:fs';
import path from 'node:path';
import { EngineError, withTimeout, type VideoSegment, type ViewportSize } from '@e2e-dev/core/engine';
import { FrameEncoder, type Ffmpeg } from '@e2e-dev/dom';
import type { Session } from '@e2e-dev/dom/cdp';
import type { WebScreencastOptions } from '../options.ts';

const CDP_TIMEOUT_MS = 2000;

interface Segment {
  readonly session: Session;
  readonly encoder: FrameEncoder;
  readonly absolute: string;
  readonly startedAt: string;
  readonly off: () => void;
}

function bounded<T>(answer: Promise<T>): Promise<T> {
  return withTimeout(answer, CDP_TIMEOUT_MS, () => new Error('the browser did not answer a screencast command'));
}

async function viewportOf(session: Session): Promise<ViewportSize> {
  const { frameTree } = await bounded(session.send('Page.getFrameTree'));
  const { executionContextId } = await bounded(session.send('Page.createIsolatedWorld', { frameId: frameTree.frame.id, worldName: 'e2e-video' }));
  const { result } = await bounded(session.send('Runtime.evaluate', { expression: '[innerWidth, innerHeight]', contextId: executionContextId, returnByValue: true }));
  const [width, height] = Array.isArray(result.value) ? result.value as unknown[] : [];
  if (typeof width !== 'number' || typeof height !== 'number' || !(width > 0 && height > 0)) throw new Error('the page did not report its viewport size');
  return { width, height };
}

export class VideoRecorder {
  private ffmpeg: string | undefined;
  private current: Segment | undefined;
  private switching: Promise<void> = Promise.resolve();
  private readonly finished: { absolute: string; startedAt: string }[] = [];
  private count = 0;
  private failure: EngineError | undefined;

  constructor(private readonly dir: string, private readonly binaries: Ffmpeg, private readonly options: WebScreencastOptions = {}, private readonly snapshotScale: () => number = () => 1) {}

  private enqueue(work: () => Promise<void>): Promise<void> {
    const pending = this.switching.then(work);
    this.switching = pending.catch(() => undefined);
    return pending;
  }

  arm(session: Session | null, signal: AbortSignal = new AbortController().signal): Promise<void> {
    return this.enqueue(async () => {
      signal.throwIfAborted();
      this.ffmpeg ??= await this.binaries.ensure(process.env, signal);
      signal.throwIfAborted();
      if (session !== null) await this.begin(session);
    });
  }

  pageOpened(session: Session): Promise<void> {
    return this.enqueue(() => this.begin(session));
  }

  pageClosing(): Promise<void> {
    return this.enqueue(() => this.end(false));
  }

  pageClosed(next?: Session): Promise<void> {
    return this.enqueue(async () => {
      await this.end(true);
      if (next !== undefined) await this.begin(next);
    });
  }

  private async snap(segment: Segment): Promise<void> {
    const { session } = segment;
    const screen = await bounded((async () => {
      const scale = this.snapshotScale();
      let clip;
      if (scale !== 1) {
        const { cssVisualViewport: view } = await session.send('Page.getLayoutMetrics');
        clip = { x: view.pageX, y: view.pageY, width: view.clientWidth, height: view.clientHeight, scale };
      }
      return session.send('Page.captureScreenshot', { format: 'jpeg', quality: this.options.quality ?? 90, ...(clip === undefined ? {} : { clip }) });
    })()).catch(() => undefined);
    if (screen !== undefined) void segment.encoder.frame(Buffer.from(screen.data, 'base64'));
  }

  private async begin(session: Session): Promise<void> {
    if (this.ffmpeg === undefined || this.current?.session === session) return;
    await this.end(false);
    const size = this.options.size ?? await viewportOf(session).catch(async () => {
      const { cssVisualViewport } = await bounded(session.send('Page.getLayoutMetrics'));
      return { width: cssVisualViewport.clientWidth, height: cssVisualViewport.clientHeight };
    });
    const width = Math.max(2, Math.floor(size.width / 2) * 2);
    const height = Math.max(2, Math.floor(size.height / 2) * 2);
    mkdirSync(this.dir, { recursive: true });
    const absolute = path.join(this.dir, this.count === 0 ? 'video.webm' : `video-part${this.count + 1}.webm`);
    const encoder = new FrameEncoder(this.ffmpeg, { width, height }, absolute);
    const off = session.on('Page.screencastFrame', (frame) => {
      void encoder.frame(Buffer.from(frame.data, 'base64'))
        .then(() => session.send('Page.screencastFrameAck', { sessionId: frame.sessionId }))
        .catch(() => undefined);
    });
    const segment = { session, encoder, absolute, startedAt: new Date().toISOString(), off };
    try {
      await bounded(session.send('Page.startScreencast', { format: 'jpeg', quality: this.options.quality ?? 90, maxWidth: width, maxHeight: height }));
    } catch (cause) {
      off();
      void session.send('Page.stopScreencast').catch(() => undefined);
      await encoder.abort();
      throw cause;
    }
    this.count += 1;
    this.current = segment;
    await this.snap(segment);
  }

  private async end(closed: boolean, discard = false): Promise<void> {
    const segment = this.current;
    this.current = undefined;
    if (segment === undefined) return;
    const { session, encoder, absolute, startedAt } = segment;
    if (!closed && !discard) await this.snap(segment);
    segment.off();
    if (!closed) await bounded(session.send('Page.stopScreencast')).catch(() => undefined);
    if (discard) return encoder.abort();
    try {
      await encoder.close();
    } catch (cause) {
      this.failure ??= new EngineError('ENGINE_FAILURE', `video segment ${path.basename(absolute)} could not be finalized: ${cause instanceof Error ? cause.message : String(cause)}`, { retryable: false, cause });
      rmSync(absolute, { force: true });
      return;
    }
    if ((statSync(absolute, { throwIfNoEntry: false })?.size ?? 0) > 0) this.finished.push({ absolute, startedAt });
  }

  async stop(signal?: AbortSignal): Promise<VideoSegment[]> {
    await this.enqueue(async () => {
      this.ffmpeg = undefined;
      await this.end(false);
    });
    signal?.throwIfAborted();
    if (this.failure !== undefined) throw this.failure;
    return Promise.all(this.finished.splice(0).map(async ({ absolute, startedAt }) => ({ data: await openAsBlob(absolute, { type: 'video/webm' }), startedAt })));
  }

  abandon(_signal?: AbortSignal): Promise<void> {
    return this.enqueue(async () => {
      this.ffmpeg = undefined;
      await this.end(false, true);
      for (const { absolute } of this.finished.splice(0)) rmSync(absolute, { force: true });
    });
  }
}
