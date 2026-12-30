import { ConfigurationError, EngineError, InfrastructureError, isE2EError, TestError, translateCallFailure, type LocatorAction } from '@e2e-dev/core/engine';
import { CLOSED, GONE, NAVIGATION_RACE, ProtocolError, stale } from '@e2e-dev/dom/cdp';

export { lostFocus, notActionable, stale, unsupported } from '@e2e-dev/dom/cdp';

export const PRE_MUTATION_DETACHED = 'Node is detached before action: it is no longer in the document';

export function isPreMutationDetached(cause: unknown): boolean {
  return cause instanceof PageScriptError && cause.message.includes(PRE_MUTATION_DETACHED);
}

export class PageScriptError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'PageScriptError';
  }
}

const TAB_CLOSED = /Target crashed|the tab closed/i;

function textOf(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}

export function isStaleProtocolError(cause: unknown): boolean {
  if (cause instanceof EngineError) return cause.code === 'NODE_STALE';
  return GONE.test(textOf(cause)) || NAVIGATION_RACE.test(textOf(cause));
}

export function isNavigationRaceError(cause: unknown): boolean {
  if (cause instanceof PageScriptError) return false;
  return !(cause instanceof EngineError) && !isE2EError(cause) && NAVIGATION_RACE.test(textOf(cause));
}

function tabClosed(message: string): boolean {
  return CLOSED.test(message) || TAB_CLOSED.test(message);
}

export function isDisconnectedError(cause: unknown): boolean {
  if (cause instanceof ProtocolError) return tabClosed(cause.message);
  return !(cause instanceof EngineError) && !isE2EError(cause) && tabClosed(textOf(cause));
}

const CLOSED_WHILE_ATTACHING = 'the page closed while attaching';

export function closedWhileAttaching(): EngineError {
  return new EngineError('ENGINE_FAILURE', CLOSED_WHILE_ATTACHING, { retryable: false });
}

export function isTabClosedError(cause: unknown): boolean {
  return isDisconnectedError(cause) || (cause instanceof EngineError && cause.message === CLOSED_WHILE_ATTACHING);
}

const CRASHED_AFTER_SEND = new WeakSet<Error>();

export function pageCrashed(afterSend: boolean): EngineError {
  const error = new EngineError('ENGINE_FAILURE', 'the page crashed', { retryable: false });
  if (afterSend) CRASHED_AFTER_SEND.add(error);
  return error;
}

export function translateCdpError(cause: unknown, label: string, committed = false): Error {
  if (committed && cause instanceof Error && CRASHED_AFTER_SEND.has(cause)) {
    return new EngineError('ACTION_MAY_HAVE_COMMITTED', `${label}: the page crashed while the input was sent`, { retryable: false, cause });
  }
  if (cause instanceof EngineError || isE2EError(cause)) return translateCallFailure(cause, label, committed);
  if (isDisconnectedError(cause)) {
    if (committed) return new EngineError('ACTION_MAY_HAVE_COMMITTED', `${label}: the tab closed while the input was sent`, { retryable: false, cause });
    return new EngineError('INVALID_STATE', `${label}: the tab closed (${textOf(cause).split('\n')[0]})`, { retryable: false, cause });
  }
  if (isStaleProtocolError(cause)) {
    if (committed) return new EngineError('ACTION_MAY_HAVE_COMMITTED', `${label}: the page changed while the input was sent`, { retryable: false, cause });
    return stale(`${label}: the node is no longer in the page`, cause);
  }
  return translateCallFailure(cause, label, committed);
}

export function translateReadError(cause: unknown, label: string): Error {
  if (cause instanceof PageScriptError) {
    return new TestError('EVALUATE_FAILED', `${label} failed: the page deleted or replaced a JavaScript built-in that in-page automation code needs: ${cause.message}`, { cause });
  }
  return translateCdpError(cause, label);
}

function isSensitive(action: LocatorAction): action is Extract<LocatorAction, { kind: 'fill' }> & { sensitive: true } {
  return action.kind === 'fill' && action.sensitive;
}

function redacted(error: Error, action: LocatorAction): Error {
  if (!isSensitive(action)) return error;
  let text = error.message;
  if (action.value.length > 0) {
    for (const form of [action.value, JSON.stringify(action.value).slice(1, -1)]) text = text.replaceAll(form, '[redacted]');
  }
  if (error instanceof EngineError) return new EngineError(error.code, text, { retryable: error.retryable });
  if (isE2EError(error)) {
    if (error.category === 'configuration') return new ConfigurationError(error.code, text);
    if (error.category === 'infrastructure') return new InfrastructureError(error.code, text);
    return new TestError(error.code, text, { retryable: error.retryable });
  }
  return new EngineError('ENGINE_FAILURE', text, { retryable: false });
}

export function classifyCdpActionError(cause: unknown, action: LocatorAction, committed: boolean): Error {
  if (action.kind === 'scrollTo' && cause instanceof EngineError) return cause;
  const translated = translateCdpError(cause, action.kind, committed);
  return redacted(translated, action);
}
