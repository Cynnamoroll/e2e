import { randomUUID } from 'node:crypto';
import { compileFunction } from 'node:vm';
import type { Protocol } from 'devtools-protocol';
import { TestError, validateJsonValue } from '@e2e-dev/core/engine';
import type { Session } from '@e2e-dev/dom/cdp';

export class EvaluateError extends Error {}

export function checkJsonArgument(arg: unknown, caller: string): void {
  validateJsonValue(arg, `${caller} argument`);
}

export async function callForPlainData(
  session: Session,
  call: { readonly api: string; readonly objectId: string; readonly source: string; readonly leading?: readonly Protocol.Runtime.CallArgument[]; readonly arg: unknown; readonly userGesture?: boolean },
): Promise<unknown> {
  const refused = `e2e-refused-${randomUUID()}:`;
  const { result, exceptionDetails } = await session.send('Runtime.callFunctionOn', {
    objectId: call.objectId,
    functionDeclaration: `async function (...args) { return await (${settle.toString()})(async () => (${plainData.toString()})(await (${call.source})(...args), (reason) => { throw ${JSON.stringify(refused)} + reason; })); }`,
    arguments: [...(call.leading ?? []), call.arg === undefined ? {} : { value: call.arg }],
    returnByValue: true,
    awaitPromise: true,
    ...(call.userGesture === true ? { userGesture: true } : {}),
  });
  const thrown: unknown = exceptionDetails?.exception?.value;
  if (typeof thrown === 'string' && thrown.startsWith(refused)) throw new TestError('INVALID_ARGUMENT', `${call.api}: the result ${thrown.slice(refused.length)}`);
  if (exceptionDetails !== undefined) throw new EvaluateError(describeException(exceptionDetails));
  return result.unserializableValue === undefined ? result.value : Number(result.unserializableValue);
}

export function functionSource(fn: (...args: never[]) => unknown, caller: string): string {
  if (typeof fn !== 'function') throw new TestError('INVALID_ARGUMENT', `${caller} takes a function`);
  const source = fn.toString();
  if (compiles(source)) return source;
  const method = source.replace(/^(async\s+)?(\*\s*)?/, (_match, async: string | undefined, star: string | undefined) => `${async ?? ''}function ${star ?? ''}`);
  if (compiles(method)) return method;
  throw new TestError('INVALID_ARGUMENT', `${caller}: its function cannot be sent as source text; pass an arrow function or a function expression`);
}

function compiles(source: string): boolean {
  try {
    compileFunction(`(${source})`);
    return true;
  } catch {
    return false;
  }
}

export function describeException(details: Protocol.Runtime.ExceptionDetails): string {
  const { exception } = details;
  if (typeof exception?.value === 'string') return exception.value;
  if (exception?.description !== undefined) return exception.description.split('\n')[0] ?? details.text;
  return exception?.value === undefined ? details.text : `${details.text} ${String(exception.value)}`;
}

async function settle(run: () => unknown): Promise<unknown> {
  try {
    return await run();
  } catch (cause) {
    let message = 'the function threw a value that cannot be printed';
    try {
      const own: unknown = (cause as { message?: unknown } | null | undefined)?.message;
      message = cause instanceof Error || typeof own !== 'string' ? String(cause) : own;
    } catch {
    }
    // oxlint-disable-next-line typescript/only-throw-error -- CDP reports a thrown string by value, so describeException reads the whole message
    throw message;
  }
}

export function plainData(value: unknown, refuse: (reason: string) => never = (reason) => {
  throw new TypeError(reason);
}): unknown {
  const holders = new Set<object>();
  const plain = (raw: unknown, depth: number, at: string | undefined): unknown => {
    if (typeof raw !== 'object' || raw === null) return shape(raw, depth, at);
    let toJSON: unknown;
    try {
      toJSON = (raw as { toJSON?: unknown }).toJSON;
    } catch {
    }
    if (typeof toJSON !== 'function') return shape(raw, depth, at);
    if (holders.has(raw) || depth > 32) return undefined;
    const json: unknown = (toJSON as () => unknown).call(raw);
    if (json === raw) return shape(raw, depth, at);
    holders.add(raw);
    try {
      return shape(json, depth, at);
    } finally {
      holders.delete(raw);
    }
  };
  const shape = (item: unknown, depth: number, at: string | undefined): unknown => {
    if (typeof item === 'function' || typeof item === 'symbol') return undefined;
    if (typeof item === 'bigint') return item.toString();
    if (typeof item !== 'object' || item === null) return item;
    if (holders.has(item) || depth > 32) return undefined;
    const prototype: unknown = Object.getPrototypeOf(item);
    const instance = !Array.isArray(item) && prototype !== null && Object.getPrototypeOf(prototype) !== null;
    const tag = Object.prototype.toString.call(item);
    const keyed = /^\[object (Storage|DOMStringMap)\]$/.test(tag);
    const lossy = (Object.keys(item).length === 0 && !keyed) || /^\[object (Error|Map|Set)\]$/.test(tag);
    const reject = (): undefined => {
      if (at === undefined) return undefined;
      const maker: unknown = Object.getOwnPropertyDescriptor(prototype, 'constructor')?.value;
      const name = typeof maker === 'function' && maker.name !== '' ? maker.name : 'class instance';
      const kind = `${/^[AEIOU]/.test(name) ? 'an' : 'a'} ${name}`;
      return refuse(`${at === '' ? `is ${kind}` : `holds ${kind} at ${at}`}, which is not plain JSON. Return plain data: copy the fields you need into a plain object, or return nothing if you do not need the result`);
    };
    if (instance && lossy) return reject();
    const inner = instance ? undefined : at;
    holders.add(item);
    try {
      if (Array.isArray(item)) return item.map((entry, index) => plain(entry, depth + 1, inner === undefined ? undefined : `${inner}[${index}]`) ?? null);
      const out: Record<string, unknown> = {};
      for (const key of Object.keys(item)) {
        let read: unknown;
        try {
          read = (item as Record<string, unknown>)[key];
        } catch {
          continue;
        }
        const entry = plain(read, depth + 1, inner === undefined ? undefined : `${inner}.${key}`);
        if (entry !== undefined) Object.defineProperty(out, key, { value: entry, enumerable: true, writable: true, configurable: true });
      }
      if (instance && !keyed && Object.keys(out).length === 0) return reject();
      return out;
    } finally {
      holders.delete(item);
    }
  };
  return plain(value, 0, '');
}
