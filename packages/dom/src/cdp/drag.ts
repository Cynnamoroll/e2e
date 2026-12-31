import type { Protocol } from 'devtools-protocol';
import type { Session } from './connection.ts';

export interface DragProbe {
  arm(): Promise<void>;
  finish(): Promise<boolean>;
  cancel(): Promise<void>;
}

export interface DragPoint {
  readonly x: number;
  readonly y: number;
  readonly modifiers: number;
}

interface DragMoveOptions {
  readonly signal?: AbortSignal;
  readonly check?: () => void;
  readonly held: () => boolean;
}

export const ARM_DRAG_PROBE = `function () {
  if (typeof window.__e2eCleanupDrag === 'function') void window.__e2eCleanupDrag(false);
  let dragEvent = null;
  let didStartDrag = Promise.resolve(false);
  const onDragStart = (event) => { dragEvent = event; };
  const onMouseMove = () => {
    didStartDrag = new Promise((resolve) => {
      setTimeout(() => resolve(dragEvent !== null && !dragEvent.defaultPrevented), 0);
    });
  };
  window.addEventListener('dragstart', onDragStart, { once: true, capture: true });
  window.addEventListener('mousemove', onMouseMove, { once: true, capture: true });
  window.__e2eCleanupDrag = async (inspect) => {
    const started = inspect ? await didStartDrag : false;
    window.removeEventListener('mousemove', onMouseMove, { capture: true });
    window.removeEventListener('dragstart', onDragStart, { capture: true });
    delete window.__e2eCleanupDrag;
    return inspect && (started || (dragEvent !== null && !dragEvent.defaultPrevented));
  };
}`;

export const CLEANUP_DRAG_PROBE = `function (inspect) {
  return typeof window.__e2eCleanupDrag === 'function' ? window.__e2eCleanupDrag(inspect) : false;
}`;

const DRAG_INTERCEPT_WAIT_MS = 1_000;

function waitForDragIntercepted(
  intercepted: Promise<Protocol.Input.DragData>,
  signal: AbortSignal | undefined,
): Promise<Protocol.Input.DragData | undefined> {
  if (signal?.aborted) return Promise.resolve(undefined);
  return new Promise<Protocol.Input.DragData | undefined>((resolve) => {
    const finish = (value: Protocol.Input.DragData | undefined): void => {
      clearTimeout(timer);
      signal?.removeEventListener('abort', onAbort);
      resolve(value);
    };
    const onAbort = (): void => finish(undefined);
    const timer = setTimeout(() => finish(undefined), DRAG_INTERCEPT_WAIT_MS);
    signal?.addEventListener('abort', onAbort, { once: true });
    void intercepted.then(finish);
  });
}

export class HtmlDrag {
  private data: Protocol.Input.DragData | undefined;

  constructor(
    private readonly session: Session,
    private readonly probe?: DragProbe,
  ) {}

  active(): boolean {
    return this.data !== undefined;
  }

  reset(): void {
    this.data = undefined;
  }

  async over(point: DragPoint): Promise<void> {
    const data = this.data;
    if (data === undefined) return;
    await this.session.send('Input.dispatchDragEvent', { type: 'dragOver', x: point.x, y: point.y, data, modifiers: point.modifiers });
  }

  async end(point: DragPoint, cancel: boolean): Promise<boolean> {
    const data = this.data;
    if (data === undefined) return false;
    this.data = undefined;
    await this.session.send('Input.dispatchDragEvent', { type: cancel ? 'dragCancel' : 'drop', x: point.x, y: point.y, data, modifiers: point.modifiers });
    return true;
  }

  async move(send: () => Promise<DragPoint>, options: DragMoveOptions): Promise<void> {
    const proceed = (): void => {
      options.signal?.throwIfAborted();
      options.check?.();
    };
    let intercepted: Protocol.Input.DragData | undefined;
    let resolveIntercepted: ((data: Protocol.Input.DragData) => void) | undefined;
    const interceptedPromise = new Promise<Protocol.Input.DragData>((resolve) => {
      resolveIntercepted = resolve;
    });
    let intercepting = false;
    let armed = false;
    const off = this.session.on('Input.dragIntercepted', ({ data }) => {
      intercepted = data;
      resolveIntercepted?.(data);
    });
    let sent: DragPoint | undefined;
    try {
      intercepting = await this.session.send('Input.setInterceptDrags', { enabled: true }).then(() => true, () => false);
      proceed();
      if (intercepting && this.probe !== undefined) {
        await this.probe.arm();
        armed = true;
        proceed();
      }
      sent = await send();
      if (!intercepting) return;
      if (armed && this.probe !== undefined) {
        const expectingDrag = await this.probe.finish();
        armed = false;
        if (expectingDrag && intercepted === undefined) {
          intercepted = await waitForDragIntercepted(interceptedPromise, options.signal);
        }
      } else {
        await new Promise((resolve) => setImmediate(resolve));
      }
    } finally {
      if (armed && this.probe !== undefined) await this.probe.cancel().catch(() => undefined);
      if (intercepting) await this.session.send('Input.setInterceptDrags', { enabled: false }).catch(() => undefined);
      off();
    }
    if (intercepted === undefined || sent === undefined || !options.held()) return;
    this.data = intercepted;
    await this.session.send('Input.dispatchDragEvent', { type: 'dragEnter', x: sent.x, y: sent.y, data: intercepted, modifiers: sent.modifiers });
  }
}
