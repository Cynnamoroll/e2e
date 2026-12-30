import { EngineError } from '@e2e-dev/core/engine';

export function stale(message: string, cause?: unknown): EngineError {
  return new EngineError('NODE_STALE', message, { retryable: true, ...(cause === undefined ? {} : { cause }) });
}

export function notActionable(message: string): EngineError {
  return new EngineError('NOT_ACTIONABLE', message, { retryable: false });
}

export function unsupported(message: string): EngineError {
  return new EngineError('UNSUPPORTED_CAPABILITY', message, { retryable: false });
}

export function lostFocus(): EngineError {
  return notActionable('the element did not keep keyboard focus (the app moved it), so the input would reach another element');
}

export const GONE = /No node found|Could not find node|Node is detached|no longer in the document|No node with given id|Cannot find object with id|Could not find object with given id|Node is not an element|does not belong to the document|frame was detached|Node with given id does not belong/i;

export const NAVIGATION_RACE = /Execution context was destroyed|Cannot find context with specified id|Inspected target navigated or closed|Cannot find default execution context|Frame with the given id was not found|No frame for given id found|frame was detached|uniqueContextId not found/i;

export const CLOSED = /session detached|connection closed|Target closed|No target with given id|Session with given id not found|No session with given id/i;
