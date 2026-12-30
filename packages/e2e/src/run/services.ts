import { deserialize, serialize } from 'node:v8';
import { errorMessage, E2EError, InfrastructureError, ConfigurationError, isE2EError, TestError } from '@e2e-dev/core/lib/internal/errors';
import { isPlainObject } from '@e2e-dev/core/lib/internal/options';
import { holdSecretRegistry, type SecretRegistry } from '@e2e-dev/core/lib/secrets';
import type { ResolvedRunConfig, ResolvedService } from '../config/resolve-run.ts';
import { DEFAULT_SHUTDOWN_TIMEOUT_MS, DEFAULT_STARTUP_TIMEOUT_MS } from '../config/command.ts';
import type { NoticeLevel } from './events.ts';

const ABORTED = Symbol('aborted');

type ValuePath = readonly (string | number)[];

type ServiceFunction = (args: readonly unknown[]) => unknown;

export type ServiceWire = {
  readonly data: string;
  readonly functions: readonly ValuePath[];
  readonly hiddenNames?: readonly string[];
};

export type ServiceReply = { readonly result: string } | { readonly error: string; readonly properties: string };

export type ServiceCaller = (call: number, args: string) => Promise<ServiceReply>;

type StartedService = {
  readonly name: string;
  readonly generator: AsyncGenerator<object, void, undefined>;
  readonly controller: AbortController;
  readonly first: Promise<IteratorResult<object, void>>;
  settled: boolean;
  live: boolean;
  readonly shutdownTimeout: number;
};

type CopyCheck = {
  readonly to: string;
  readonly refuse: (problem: string) => Error;
  readonly onFunction?: (call: ServiceFunction, path: ValuePath) => unknown;
  readonly copies: Map<object, unknown>;
};

type ServiceStartOptions = {
  readonly signal: AbortSignal;
  readonly force: AbortSignal;
  starting?(name: string): void;
  ready(name: string, durationMs: number): void;
  startFailed?(cause: unknown): void;
  stopFailed(cause: unknown): void;
  readonly projectRoot: string;
  readonly env: NodeJS.ProcessEnv;
  readonly notice?: ((name: string, message: string, level: NoticeLevel) => void) | undefined;
  readonly failed?: ((name: string, cause: E2EError) => void) | undefined;
  readonly registry?: SecretRegistry | undefined;
  readonly needed?: ServiceView | undefined;
};

export type RunServices = {
  readonly wire: ServiceWire;
  readonly call: ServiceCaller;
  stop(onFailure: (cause: unknown) => void): Promise<void>;
};

export const NO_SERVICES: RunServices = {
  wire: { data: encode({}), functions: [] },
  call: async () => errorReply(new Error("this run doesn't have any services")),
  stop: async () => undefined,
};

function visibleServiceNames(services: readonly ResolvedService[], needs: readonly string[]): readonly string[] {
  return services.filter(({ name, service }) => service.autoStart !== false || needs.includes(name)).map(({ name }) => name);
}

export function servicesToStart(services: readonly ResolvedService[], needs: readonly string[]): readonly ResolvedService[] {
  const starting = new Set(visibleServiceNames(services, needs));

  for (const { name, needs: own } of services.toReversed()) {
    if (starting.has(name)) {
      for (const need of own) {
        starting.add(need);
      }
    }
  }

  return services.filter(({ name }) => starting.has(name));
}

export type ServiceView = Pick<RunServices, 'wire' | 'call'>;

export function targetServiceViews(
  config: ResolvedRunConfig,
  started: readonly ResolvedService[],
  services: RunServices,
): ReadonlyMap<string, ServiceView> {
  const views = new Map<string, ServiceView>();
  const configured = config.services.map(({ name }) => name);
  return new Map(config.targets.map((target) => {
    const names = visibleServiceNames(started, target.needs);
    const key = JSON.stringify(names);
    let view = views.get(key);
    if (!view) {
      const { wire, call } = pickServices(services, names);
      const hiddenNames = configured.filter((name) => !names.includes(name));
      view = { wire: { ...wire, hiddenNames }, call };
      views.set(key, view);
    }
    return [target.name, view];
  }));
}

export type ServicesForTarget = (targetName: string) => Readonly<Record<string, unknown>>;

export function serviceCopies(viewFor: (name: string) => ServiceView | undefined): ServicesForTarget {
  const copies = new Map<string, Readonly<Record<string, unknown>>>();
  return (name) => {
    let values = copies.get(name);
    if (!values) {
      values = copyServiceValues(viewFor(name) ?? NO_SERVICES);
      copies.set(name, values);
    }
    return values;
  };
}

function pickServices(services: ServiceView, names: readonly string[]): ServiceView {
  if (names.length === 0) {
    return NO_SERVICES;
  }

  const data = decode(services.wire.data);

  if (!isPlainObject(data) || Object.keys(data).every((name) => names.includes(name))) {
    return services;
  }

  const values = Object.create(null) as Record<string, unknown>;

  for (const [name, value] of Object.entries(data)) {
    if (names.includes(name)) {
      values[name] = value;
    }
  }

  const functions = services.wire.functions.flatMap((path, index) => (names.includes(String(path[0])) ? [{ path, call: services.call, index }] : []));

  return forwardServices(values, functions);
}

export function mergeServices(parts: readonly RunServices[]): ServiceView {
  const values = Object.create(null) as Record<string, unknown>;

  for (const part of parts) {
    const data = decode(part.wire.data);

    if (isPlainObject(data)) {
      Object.assign(values, data);
    }
  }

  const functions = parts.flatMap((part) => part.wire.functions.map((path, index) => ({ path, call: part.call, index })));

  return forwardServices(values, functions);
}

function forwardServices(values: object, functions: readonly { path: ValuePath; call: ServiceCaller; index: number }[]): ServiceView {
  const call: ServiceCaller = async (index, args) => {
    const entry = functions[index];

    if (entry === undefined) {
      return errorReply(new Error(`no service function has index ${index}`));
    }

    return entry.call(entry.index, args);
  };
  return { wire: { data: encode(values), functions: functions.map(({ path }) => path) }, call };
}

export async function startByNeeds(
  services: readonly ResolvedService[],
  signal: AbortSignal,
  start: (entry: ResolvedService, signal: AbortSignal, failed: (cause: unknown) => void) => Promise<void>,
  startFailed?: (cause: unknown) => void,
): Promise<void> {
  const failure = new AbortController();
  const starting = AbortSignal.any([signal, failure.signal]);
  const waiting = new Set(services.toSorted((a, b) => a.index - b.index));
  const unready = new Set(services.map(({ name }) => name));

  const failed = (cause: unknown): void => {
    if (failure.signal.aborted) {
      return;
    }

    startFailed?.(cause);
    failure.abort(cause);
  };

  const launchReady = async (): Promise<void> => {
    if (failure.signal.aborted) {
      return;
    }

    const eligible = [...waiting].filter(({ needs }) => needs.every((need) => !unready.has(need)));

    await Promise.all(eligible.map(async (entry) => {
      waiting.delete(entry);

      try {
        await start(entry, starting, failed);
      } catch (cause) {
        failed(cause);
        return;
      }

      unready.delete(entry.name);
      await launchReady();
    }));
  };

  await launchReady();
  failure.signal.throwIfAborted();
}

export async function startServices(services: readonly ResolvedService[], options: ServiceStartOptions): Promise<RunServices> {
  const { force, registry, needed } = options;
  const hold = (): (() => void) => (registry === undefined ? () => undefined : holdSecretRegistry(registry));
  const started: StartedService[] = [];
  const values = new Map<string, unknown>();
  const functions: { readonly path: ValuePath; readonly call: ServiceFunction }[] = [];

  const wire = (): ServiceWire => {
    const ordered = Object.create(null) as Record<string, unknown>;

    for (const { name } of services) {
      if (values.has(name)) {
        ordered[name] = values.get(name);
      }
    }

    return { data: encode(ordered), functions: functions.map(({ path }) => path) };
  };

  const call: ServiceCaller = async (index, args) => {
    const entry = functions[index];

    if (entry === undefined) {
      return errorReply(new Error(`no service function has index ${index}`));
    }

    let result: unknown;

    try {
      const decoded = decode(args);

      result = await entry.call(Array.isArray(decoded) ? decoded : []);
    } catch (cause) {
      return errorReply(cause);
    }

    try {
      const copy = copyValue(result, [], {
        to: 'the caller',
        refuse: (problem) => new Error(`it returned ${problem}`),
        copies: new Map(),
      });

      return { result: encode(copy) };
    } catch (cause) {
      return errorReply(cause);
    }
  };

  const stop = async (onFailure: (cause: unknown) => void): Promise<void> => {
    const stopping = started.splice(0).toReversed();
    const starting = stopping.filter(({ settled }) => !settled);
    const ready = stopping.filter(({ settled }) => settled);
    const release = hold();

    const abortAll = (): void => {
      for (const service of stopping) {
        service.controller.abort();
      }
    };

    if (force.aborted) {
      abortAll();
    } else {
      force.addEventListener('abort', abortAll, { once: true });
    }

    const stopOne = async (service: StartedService): Promise<void> => {
      try {
        await stopService(service, force);
      } catch (cause) {
        onFailure(cause);
      }
    };

    try {
      await Promise.all(starting.map(stopOne));

      for (const service of ready) {
        await stopOne(service);
      }
    } finally {
      force.removeEventListener('abort', abortAll);
      release();
    }
  };

  const release = hold();

  try {
    await startByNeeds(services, options.signal, async (entry, signal) => {
      const { name, needs } = entry;
      if (signal.aborted) {
        return;
      }

      options.starting?.(name);

      if (signal.aborted) {
        return;
      }

      const startedAt = Date.now();
      const available = needs.length === 0 ? NO_SERVICES : pickServices(needed ?? { wire: wire(), call }, needs);
      const received: Record<string, object | undefined> = Object.assign(Object.create(null) as Record<string, object | undefined>, copyServiceValues(available));
      const result = await startService(entry, received, started, { ...options, signal });
      if (result === ABORTED || signal.aborted) return;
      const { value } = result;

      if (!isPlainObject(value)) {
        throw new ConfigurationError('INVALID_SERVICE_VALUE', `service "${name}" yielded ${describe(value)}. Yield a plain object, like { url }`);
      }

      const copy = copyValue(value, [], {
        to: 'tests',
        refuse: (problem) => new ConfigurationError('INVALID_SERVICE_VALUE', `service "${name}" yielded ${problem}`),
        onFunction: (run, path) => {
          functions.push({ path: [name, ...path], call: run });

          return null;
        },
        copies: new Map(),
      });

      values.set(name, copy);
      options.ready(name, Date.now() - startedAt);
    }, (cause) => options.startFailed?.(cause));

    return {
      wire: wire(),
      call,
      stop,
    };
  } catch (cause) {
    await stop((failure) => options.stopFailed(failure));

    throw cause;
  } finally {
    release();
  }
}

async function startService(
  { name, service }: ResolvedService,
  needed: Readonly<Record<string, object | undefined>>,
  started: StartedService[],
  { signal, projectRoot, env, notice, failed }: ServiceStartOptions,
): Promise<{ value: unknown } | typeof ABORTED> {
  const limitMs = service.startupTimeout ?? DEFAULT_STARTUP_TIMEOUT_MS;
  const controller = new AbortController();
  const shutdownTimeout = service.shutdownTimeout ?? DEFAULT_SHUTDOWN_TIMEOUT_MS;
  let entry: StartedService | undefined;

  const context = {
    signal: controller.signal,
    services: needed,
    projectRoot,
    env,
    notice: (message: unknown, level?: NoticeLevel) => notice?.(name, String(message), level === 'warning' ? 'warning' : 'info'),
    fail: (cause: unknown) => {
      if (entry?.live !== true) return;
      entry.live = false;
      failed?.(name, serviceFailure(name, cause));
    },
  };
  let generator: AsyncGenerator<object, void, undefined>;

  try {
    generator = service.start(context);
  } catch (cause) {
    throw startFailure(name, cause);
  }

  const returned: unknown = generator;

  if (typeof returned !== 'object' || returned === null || !(Symbol.asyncIterator in returned)) {
    void Promise.resolve(returned).catch(() => undefined);

    throw new InfrastructureError('SERVICE_START_FAILED', `service "${name}" needs an async generator for start, like async *start() { ... }`);
  }

  const first = Promise.resolve()
    .then((): IteratorResult<object, void> | Promise<IteratorResult<object, void>> => {
      if (signal.aborted) {
        return { done: true, value: undefined };
      }

      started.push(startedEntry);

      return generator.next();
    })
    .catch((cause: unknown) => {
      throw startFailure(name, cause);
    });

  const startedEntry: StartedService = { name, generator, controller, first, settled: false, live: false, shutdownTimeout };
  entry = startedEntry;

  const settle = (): void => {
    startedEntry.settled = true;
  };

  void first.then(settle, settle);

  const timer = setTimeout(() => {
    controller.abort(new InfrastructureError('SERVICE_START_FAILED', `service "${name}" didn't yield within ${limitMs / 1000} seconds`));
  }, limitMs);

  const cancel = (): void => controller.abort(signal.reason);

  signal.addEventListener('abort', cancel, { once: true });

  try {
    const aborted = new Promise<typeof ABORTED>((resolve) => {
      if (controller.signal.aborted) {
        resolve(ABORTED);
      } else {
        controller.signal.addEventListener('abort', () => resolve(ABORTED), { once: true });
      }
    });

    const result = await Promise.race([first, aborted]);

    if (signal.aborted) {
      return ABORTED;
    }

    if (result === ABORTED) {
      throw controller.signal.reason;
    }

    if (result.done === true) {
      throw new InfrastructureError(
        'SERVICE_START_FAILED',
        `service "${name}" finished without yielding. Yield a value once between the startup code and the stop code`,
      );
    }

    startedEntry.live = true;

    return { value: result.value };
  } finally {
    clearTimeout(timer);
    signal.removeEventListener('abort', cancel);
  }
}

async function stopService(service: StartedService, force: AbortSignal): Promise<void> {
  service.live = false;
  const { name, generator, controller, first, settled, shutdownTimeout: limitMs } = service;
  let resumed = false;

  let resolveForced = (): void => undefined;

  const forced = new Promise<false>((resolve) => {
    resolveForced = () => resolve(false);
  });

  const abort = (): void => {
    controller.abort();
    resolveForced();
  };

  if (force.aborted) {
    abort();
  } else {
    force.addEventListener('abort', abort, { once: true });
  }

  let timer: NodeJS.Timeout | undefined;

  const expired = new Promise<typeof ABORTED>((resolve) => {
    timer = setTimeout(() => {
      controller.abort();
      resolve(ABORTED);
    }, limitMs);
  });

  const untilStopped = async <T>(promise: Promise<T>): Promise<T> => {
    const outcome = await Promise.race([promise, expired]).catch((cause: unknown) => {
      throw new InfrastructureError('SERVICE_STOP_FAILED', `service "${name}" failed to stop: ${errorMessage(cause)}`, { cause });
    });

    if (outcome !== ABORTED) {
      return outcome;
    }

    void promise.catch(() => undefined);

    throw new InfrastructureError('SERVICE_STOP_FAILED', `service "${name}" didn't stop within ${limitMs / 1000} seconds`);
  };

  try {
    const outcome = first.then((result) => result.done !== true, () => false);

    const yielded = settled ? await untilStopped(outcome) : await Promise.race([outcome, forced, expired.then(() => false)]);

    if (!yielded) {
      return;
    }

    resumed = true;

    const next = await untilStopped(generator.next());

    if (next.done !== true) {
      await untilStopped(generator.return(undefined));

      throw new InfrastructureError(
        'SERVICE_STOP_FAILED',
        `service "${name}" yielded a second time. Yield only once, and put stop code after the yield`,
      );
    }
  } finally {
    clearTimeout(timer);
    force.removeEventListener('abort', abort);

    if (!resumed) {
      void first
        .then(async (result) => {
          if (result.done !== true && (await generator.next()).done !== true) {
            await generator.return(undefined);
          }
        })
        .catch(() => undefined);
    }
  }
}

function startFailure(name: string, cause: unknown): E2EError {
  if (isE2EError(cause) && cause.category !== 'test') {
    return attributed(name, cause);
  }

  return new InfrastructureError('SERVICE_START_FAILED', `service "${name}" failed to start: ${errorMessage(cause)}`, { cause });
}

function serviceFailure(name: string, cause: unknown): E2EError {
  if (isE2EError(cause) && cause.category !== 'test') {
    return attributed(name, cause);
  }

  return new InfrastructureError('APP_UNREACHABLE', `service "${name}" failed: ${errorMessage(cause)}`, { cause });
}

function attributed(name: string, cause: Error & { category: E2EError['category']; code: string; retryable: boolean; details?: E2EError['details'] }): E2EError {
  return new E2EError(cause.category, cause.code, `service "${name}": ${cause.message}`, {
    cause,
    retryable: cause.retryable,
    ...(cause.details === undefined ? {} : { details: cause.details }),
  });
}

function copyValue(value: unknown, path: ValuePath, check: CopyCheck, inside?: 'a Map' | 'a Set'): unknown {
  const container = inside === undefined ? '' : ` inside ${inside}`;
  const location = path.length === 0 ? '' : ` at ${pathLabel(path)}`;
  const where = `${container}${location}`;

  if (typeof value === 'function') {
    if (check.onFunction === undefined) {
      throw check.refuse(`a function${where}, which can't be copied to ${check.to}`);
    }

    if (inside !== undefined) {
      throw check.refuse(`a function${where}, but only plain objects and arrays can hold functions for tests`);
    }

    return check.onFunction((args) => Reflect.apply(value, undefined, args), path);
  }

  if (typeof value === 'object' && value !== null) {
    const copied = check.copies.get(value);

    if (copied !== undefined) {
      if (inside !== undefined && reachesFunction(value, new Set())) {
        throw check.refuse(`${Array.isArray(value) ? 'an array' : 'an object'} holding a function${where}, but only plain objects and arrays can hold functions for tests`);
      }

      return copied;
    }

    if (Array.isArray(value) && Object.getPrototypeOf(value) === Array.prototype) {
      const copy: unknown[] = [];

      check.copies.set(value, copy);

      for (const [index, item] of value.entries()) {
        copy.push(copyValue(item, [...path, index], check, inside));
      }

      return copy;
    }

    if (isPlainObject(value)) {
      const copy = Object.create(null) as Record<string, unknown>;

      check.copies.set(value, copy);

      for (const [key, item] of Object.entries(value)) {
        copy[key] = copyValue(item, [...path, key], check, inside);
      }

      return copy;
    }

    if (value instanceof Map && Object.getPrototypeOf(value) === Map.prototype) {
      const copy = new Map<unknown, unknown>();

      check.copies.set(value, copy);

      for (const [key, item] of value) {
        copy.set(copyValue(key, path, check, 'a Map'), copyValue(item, path, check, 'a Map'));
      }

      return copy;
    }

    if (value instanceof Set && Object.getPrototypeOf(value) === Set.prototype) {
      const copy = new Set<unknown>();

      check.copies.set(value, copy);

      for (const item of value) {
        copy.add(copyValue(item, path, check, 'a Set'));
      }

      return copy;
    }
  }

  let clone: unknown;

  try {
    clone = deserialize(serialize(value));
  } catch (cause) {
    if (typeof value === 'object' && value !== null) {
      throw check.refuse(`${describe(value)}${where}, which can't be copied to ${check.to}. Put its data in a plain object`);
    }

    throw check.refuse(`a value${where} that can't be copied to ${check.to}: ${errorMessage(cause)}`);
  }

  if (typeof value === 'object' && value !== null) {
    if (Object.getPrototypeOf(clone) !== Object.getPrototypeOf(value)) {
      throw check.refuse(`${describe(value)}${where}, which loses its class when it's copied to ${check.to}. Put its data in a plain object`);
    }

    check.copies.set(value, value);
  }

  return value;
}

function reachesFunction(value: unknown, seen: Set<object>): boolean {
  if (typeof value === 'function') {
    return true;
  }

  if (typeof value !== 'object' || value === null || seen.has(value)) {
    return false;
  }

  seen.add(value);

  if (Array.isArray(value)) {
    return value.some((item) => reachesFunction(item, seen));
  }

  if (value instanceof Map) {
    return [...value].some(([key, item]) => reachesFunction(key, seen) || reachesFunction(item, seen));
  }

  if (value instanceof Set) {
    return [...value].some((item) => reachesFunction(item, seen));
  }

  return isPlainObject(value) && Object.values(value).some((item) => reachesFunction(item, seen));
}

function pathLabel(path: ValuePath): string {
  return path
    .map((key, index) => {
      if (typeof key === 'number') {
        return `[${key}]`;
      }

      return index === 0 ? key : `.${key}`;
    })
    .join('');
}

function describe(value: unknown): string {
  if (value === null || value === undefined) {
    return String(value);
  }

  if (Array.isArray(value) && Object.getPrototypeOf(value) === Array.prototype) {
    return 'an array';
  }

  if (typeof value !== 'object') {
    return `a ${typeof value}`;
  }

  const name: unknown = Reflect.getPrototypeOf(value)?.constructor?.name;

  return typeof name === 'string' && name !== '' ? `an instance of ${name}` : 'an object with a prototype';
}

function encode(value: unknown): string {
  return serialize(value).toString('base64');
}

function decode(data: string): unknown {
  return deserialize(Buffer.from(data, 'base64'));
}

function errorReply(thrown: unknown): ServiceReply {
  try {
    const properties: Record<string, unknown> =
      thrown instanceof Error
        ? Object.fromEntries(
            (
              [...Object.entries(thrown), ['name', thrown.name], ['message', thrown.message], ['stack', thrown.stack]] as [string, unknown][]
            ).filter(([, value]) => {
              try {
                serialize(value);
                return true;
              } catch {
                return false;
              }
            }),
          )
        : {};

    try {
      return { error: encode(thrown), properties: encode(properties) };
    } catch {
      return { error: encode(new Error(errorMessage(thrown))), properties: encode(properties) };
    }
  } catch {
    return { error: encode(new Error("the service function threw an error that can't be read")), properties: encode({}) };
  }
}

export function copyServiceValues({ wire, call: caller }: ServiceView): Readonly<Record<string, unknown>> {
  const data = decode(wire.data);
  const values = isPlainObject(data) ? data : {};

  for (const name of wire.hiddenNames ?? []) {
    if (name in Object.prototype) {
      Object.defineProperty(values, name, { value: undefined, enumerable: false, configurable: true });
    }
  }

  for (const [index, path] of wire.functions.entries()) {
    const parent = path.slice(0, -1).reduce<unknown>((value, key) => {
      const holder = Object(value) as object;
      return Object.hasOwn(holder, key) ? Reflect.get(holder, key) : undefined;
    }, values);

    Reflect.set(Object(parent), String(path.at(-1)), serviceFunction(index, `services.${pathLabel(path)}()`, caller));
  }

  return values;
}

function serviceFunction(index: number, label: string, caller: ServiceCaller): (...args: unknown[]) => Promise<unknown> {
  return async (...args) => {
    const callSite = new Error();

    const copy = copyValue(args, ['arguments'], {
      to: 'the service',
      refuse: (problem) => new TestError('INVALID_ARGUMENT', `${label} was passed ${problem}`),
      copies: new Map(),
    });

    const reply = await caller(index, encode(copy));

    if ('result' in reply) {
      return decode(reply.result);
    }

    const thrown = decode(reply.error);
    const error = thrown instanceof Error ? Object.assign(thrown, decode(reply.properties)) : new Error(errorMessage(thrown));

    error.message = `${label} failed: ${error.message}`;

    const frames = (stack: string | undefined): string[] => (stack ?? '').split('\n').filter((line) => line.trimStart().startsWith('at '));

    error.stack = [
      `${error.name}: ${error.message}`,
      ...frames(thrown instanceof Error ? thrown.stack : undefined),
      ...frames(callSite.stack),
    ].join('\n');

    throw error;
  };
}
