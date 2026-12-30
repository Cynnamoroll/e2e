import { EngineError, isE2EError, translateCallFailure } from '@e2e-dev/core/engine';
import { CLOSED, GONE, NAVIGATION_RACE, stale } from '@e2e-dev/dom/cdp';

export { lostFocus, notActionable, stale, unsupported } from '@e2e-dev/dom/cdp';

export function invalidState(message: string): EngineError {
  return new EngineError('INVALID_STATE', message, { retryable: false });
}

function textOf(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}

export function nodeGone(cause: unknown): boolean {
  return GONE.test(textOf(cause)) || NAVIGATION_RACE.test(textOf(cause));
}

export function closedWindow(cause: unknown): boolean {
  return CLOSED.test(textOf(cause));
}

export function tornDown(cause: unknown): boolean {
  return NAVIGATION_RACE.test(textOf(cause));
}

export function translate(cause: unknown, label: string, committed: boolean): Error {
  if (cause instanceof EngineError || isE2EError(cause)) return translateCallFailure(cause, label, committed);
  const message = textOf(cause);
  if (CLOSED.test(message)) {
    if (committed) return new EngineError('ACTION_MAY_HAVE_COMMITTED', `${label}: the window closed while the input was sent`, { retryable: false, cause });
    return new EngineError('INVALID_STATE', `${label}: the window closed (${message.split('\n')[0]})`, { retryable: false, cause });
  }
  if (nodeGone(cause)) {
    if (committed) return new EngineError('ACTION_MAY_HAVE_COMMITTED', `${label}: the node went away while the input was sent`, { retryable: false, cause });
    return stale(`${label}: the node is no longer in the window`, cause);
  }
  return translateCallFailure(cause, label, committed);
}
