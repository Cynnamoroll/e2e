/** Synchronous registration during module evaluation. */

import { realPath } from './real-path.ts';
import { findSourceMap, type SourceMap, type SourceMapping } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { getCallSites, types, type CallSiteObject } from 'node:util';
import { testCaseBrand } from '@e2e-dev/core/lib/internal/brands';
import { describeValue } from '@e2e-dev/core/lib/config/validate';
import { isRecordingMode, legacyTraceSpelling, RECORDING_MODES } from '../run/recording-modes.ts';
import { CollectionError } from '@e2e-dev/core/lib/internal/errors';
import { MAX_TIMER_MS } from '@e2e-dev/core/lib/internal/time';
import { validateTitle } from '@e2e-dev/core/lib/internal/ids';
import { realmSlot } from '@e2e-dev/core/lib/internal/realm-slot';
import { registrarModuleSlot } from '../internal/registrar-modules.ts';
import { expectedFailureOption, markRunningTestExpectedToFail } from '../internal/expected-failure.ts';
import { setRunningTestTimeout, slowRunningTest } from '../internal/test-timeout.ts';
import { runTestStep } from '../internal/test-step.ts';
import { fixmeReason, parseModifierCall, skipRunningTest } from '../internal/skip.ts';
import { formatEachTitle, readRows } from './each.ts';
import { unknownKeyMessage } from '@e2e-dev/core/lib/internal/options';
import type { SourceLocation } from '@e2e-dev/core/lib/internal/source';
import { fixtureNames, type FixtureUserFn } from './fixture-names.ts';
import { checkDeclaredFixtures, describeFixture, describeUser } from './fixture-plan.ts';
import { DIRECT_FRAMES, evaluatingModule, MODULE_LOADER } from './evaluating-module.ts';
import { onBun } from '../internal/runtime.ts';
import { fixtureIdentities } from './fixture-identity.ts';
import { checkParallel, checkParallelNesting, configuredParallel } from './parallel.ts';
import type { Engine } from '@e2e-dev/core/lib/engine/index';
import type { FixtureScope, TestFixtures } from '../types/fixtures.ts';
import type { ConfigBase, ConfigFixtures, FixtureFn, InferredConfig, WorkerFixtures } from '../types/fixtures.ts';
import { displayPath } from '@e2e-dev/core/lib/internal/paths';
import { configSourceOf, type ActiveConfigContext } from '../config/config-identity.ts';
import type {
  DescribeAPI,
  DescribeConfigureOptions,
  DescribeOptions,
  DescribeRegistrar,
  EachFn,
  EachRegistrar,
  SetupOptions,
  TestAPI,
  TestCase,
  TestHookFn,
  TestOptions,
  TestRegistrar,
} from '../types/test.ts';

export interface GroupNode {
  readonly title: string;
  readonly options: DescribeOptions;
  readonly parent: GroupNode | undefined;
  readonly serial: boolean;
  /** The group's `parallel`, from its options or a `describe.configure()` call in its body. */
  parallel: boolean | undefined;
}

/**
 * How a test was registered; `fixme` and `todo` carry their own skip causes.
 * Focus is separate: `only` in its options or its groups' (`focusedTests`).
 */
export type TestMode = 'normal' | 'skip' | 'fixme' | 'todo';

/**
 * A registered test or hook body. `TestAPI` types what each receives; at run
 * time it gets the object its attempt or suite hook binds (`bindFixtures`).
 */
export type TestBody = TestHookFn<object>;

/**
 * One fixture a `test.extend()` call defined: its name, its setup/teardown
 * function, and how long one instance lives. A worker keeps one instance per
 * `identity` and the instances of the worker fixtures it names. The fixtures it
 * depends on are the ones its function names (`fixtureNames`). One named
 * like a built-in fixture, or like an earlier fixture of its chain, extends
 * it: inside its function its own name is the fixture it extends.
 */
export interface FixtureDefinition {
  readonly name: string;
  readonly fn: FixtureFn<object, unknown>;
  /** The fixtures `fn` names in its first parameter: what it depends on. */
  readonly names: readonly string[];
  /**
   * The scope it declares. A plain function declares none: it has the scope
   * of the fixture it extends, and is a test fixture when it extends none.
   */
  readonly scope: FixtureScope | undefined;
  /**
   * Whether it declares itself set up for every test (or once per worker)
   * whether or not anything names it. One that does not say has the `auto`
   * of the fixture it extends, and is set up on demand when it extends none.
   */
  readonly auto: boolean | undefined;
  /**
   * Which `test.extend()` call of its chain defined it, counted from 0. A
   * fixture sees the fixtures of its own call and of the ones before it.
   */
  readonly layer: number;
  /** Where its `test.extend()` call is. */
  readonly source?: SourceLocation | undefined;
  /** What every evaluation of its module calls it (`fixture-identity.ts`); a worker keys instances by identity and the instances of the worker fixtures it names. */
  readonly identity?: string | undefined;
}

export interface RegisteredTest {
  readonly kind: 'test' | 'setup';
  readonly title: string;
  readonly titlePath: readonly string[];
  readonly declarationIndex: number;
  readonly options: TestOptions;
  readonly sessions: readonly string[];
  /** The tags the test declares: its describe chain's, outermost first, then its own, each once. */
  readonly tags: readonly string[];
  /** The body, called with the fixtures it names; its `test` typed what those are. */
  readonly fn: TestBody;
  /** The fixtures `fn` names in its first parameter: the ones its attempt sets up for it. */
  readonly names: readonly string[];
  /** The `test.extend()` chain the test was registered through, outermost definition first. */
  readonly fixtures: readonly FixtureDefinition[];
  readonly group: GroupNode | undefined;
  readonly mode: TestMode;
  readonly source: SourceLocation | undefined;
}

interface HookBase {
  readonly group: GroupNode | undefined;
  readonly declarationIndex: number;
  readonly fn: TestBody;
  /** The fixtures `fn` names in its first parameter. */
  readonly names: readonly string[];
  /** The `test.extend()` chain the hook was registered through. */
  readonly fixtures: readonly FixtureDefinition[];
  /** Where the hook was registered. */
  readonly source?: SourceLocation | undefined;
}

/**
 * A per-test hook: runs with the attempt's fixtures. At run time the hook
 * receives the test's fixture object, which the test's own chain shapes.
 */
export interface TestHook extends HookBase {
  readonly kind: 'beforeEach' | 'afterEach';
}

/**
 * A suite hook: runs once per scope instance with worker fixtures only, the
 * built-in ones and the worker fixtures of the chain it was registered through.
 */
export interface SuiteHook extends HookBase {
  readonly kind: 'beforeAll' | 'afterAll';
}

export type RegisteredHook = TestHook | SuiteHook;
type HookDeclaration = Pick<RegisteredHook, 'kind' | 'fn' | 'fixtures'>;

export interface ModuleRegistration {
  readonly tests: readonly RegisteredTest[];
  readonly hooks: readonly RegisteredHook[];
  /** The file scope's `parallel`, set by a top-level `describe.configure()`. */
  readonly parallel?: boolean | undefined;
}

const SESSION_NAME_PATTERN = /^[A-Za-z0-9_.-]{1,128}$/;

class Collector {
  readonly tests: RegisteredTest[] = [];
  readonly hooks: RegisteredHook[] = [];
  private currentGroup: GroupNode | undefined = undefined;
  private declarationCounter = 0;
  private closed = false;
  private fileParallel: boolean | undefined = undefined;
  private readonly groups: GroupNode[] = [];
  /** Real path of the module being collected, the file a test's source prefers. */
  readonly moduleFile: string | undefined;
  /** Per-collection cache of call-site script paths and source-map checks. */
  readonly scriptCache: ScriptCache = new Map();

  constructor(
    moduleFile: string | undefined,
    /** Rewrites a registered secret value in a title to its marker. */
    private readonly redactTitle: (title: string) => string,
    readonly activeConfig?: ActiveConfigContext,
  ) {
    this.moduleFile = moduleFile === undefined ? undefined : realPath(moduleFile);
  }

  /** Releases cached `SourceMap` and script metadata when collection finishes. */
  clearCache(): void {
    this.scriptCache.clear();
  }

  close(): ModuleRegistration {
    this.closed = true;
    checkParallelNesting(this.groups, this.fileParallel);
    return { tests: this.tests, hooks: this.hooks, parallel: this.fileParallel };
  }

  /**
   * The title as it registers: validated as written, redacted, then
   * normalized to NFC, and validated again, since a marker can be longer
   * than the value it replaces.
   */
  private title(raw: string): string {
    const rawError = validateTitle(raw);
    if (rawError !== null) throw new CollectionError(rawError);
    const title = this.redactTitle(raw).normalize('NFC');
    const error = title === raw.normalize('NFC') ? null : validateTitle(title);
    if (error !== null) throw new CollectionError(`${error} once secret values are redacted`);
    return title;
  }

  private assertOpen(api: string): void {
    if (this.closed) {
      throw new CollectionError(
        `${api} was called after module evaluation finished; registration must be synchronous`,
      );
    }
  }

  /** Whether registration is inside a serial group, at any depth. */
  get inSerialGroup(): boolean {
    return insideSerial(this.currentGroup);
  }

  /**
   * Registers one test. Its fixtures are the ones `fn` names in its first
   * parameter, unless `namedBy` says which function and parameter name them:
   * a `test.each` row runs a wrapper, and the body it wraps takes the
   * fixtures after the row. `captured` is the stack its source is read from,
   * when the caller already chose it (`rowFrames`).
   */
  registerTest(
    kind: 'test' | 'setup',
    mode: TestMode,
    title: string,
    options: TestOptions,
    sessions: readonly string[],
    fn: TestBody,
    fixtures: readonly FixtureDefinition[],
    namedBy?: { readonly fn: FixtureUserFn; readonly position: number },
    captured?: CapturedFrames,
  ): TestCase {
    this.assertOpen(kind === 'setup' ? 'test.setup()' : 'test()');
    const normalizedTitle = this.title(title);
    if (typeof fn !== 'function') throw new CollectionError('test body must be a function');
    if (kind === 'setup') {
      if (this.currentGroup !== undefined) {
        throw new CollectionError('setup tests must be top-level; they cannot appear in describe');
      }
      if (sessions.length === 0) {
        throw new CollectionError('setup tests must declare at least one session');
      }
      if (Array.isArray(options.agent)) {
        throw new CollectionError(
          'a setup test runs once per target and pins at most one agent; agent must be a single name',
        );
      }
      for (const name of sessions) {
        if (!SESSION_NAME_PATTERN.test(name)) {
          throw new CollectionError(
            `invalid session name ${JSON.stringify(name)}: names are 1 through 128 ASCII letters, numbers, "_", "-", or "."`,
          );
        }
      }
      if (new Set(sessions).size !== sessions.length) {
        throw new CollectionError('duplicate session names in one setup declaration');
      }
    }
    validateTestOptions(options, this.currentGroup, kind);
    const titlePath = [...groupTitles(this.currentGroup), normalizedTitle];
    const source = captureSource(this.moduleFile, this.scriptCache, captured);
    const registered: RegisteredTest = {
      kind,
      title: normalizedTitle,
      titlePath,
      declarationIndex: this.declarationCounter,
      options,
      sessions,
      tags: declaredTags(this.currentGroup, options),
      fn,
      names: fixtureNames(namedBy?.fn ?? fn, describeUser({ kind, titlePath }), source, namedBy?.position),
      fixtures,
      group: this.currentGroup,
      mode,
      source,
    };
    this.declarationCounter += 1;
    this.tests.push(registered);
    return Object.freeze({ [testCaseBrand]: true as const });
  }

  registerDescribe(title: string, given: DescribeOptions, body: () => unknown, api: string, mark: GroupMark | undefined): void {
    this.assertOpen(api);
    const normalizedTitle = this.title(title);
    if (typeof body !== 'function') throw new CollectionError('describe body must be a function');
    // The caller's own options are checked, not the copy that adds the mark, which keeps only enumerable keys.
    validateDescribeOptions(given, this.currentGroup, mark);
    checkParallel('describe options', given.parallel, given.serial === true);
    const options = mark === undefined ? given : { ...given, [mark]: true };
    const group: GroupNode = {
      title: normalizedTitle,
      options,
      parent: this.currentGroup,
      serial: options.serial === true,
      parallel: options.parallel,
    };
    this.groups.push(group);
    const previous = this.currentGroup;
    this.currentGroup = group;
    try {
      const result = body();
      if (isPromiseLike(result)) {
        throw new CollectionError(
          `describe body for ${JSON.stringify(group.title)} must finish synchronously`,
        );
      }
    } finally {
      this.currentGroup = previous;
    }
  }

  /** Sets `parallel` on the scope being registered: the enclosing group, or the file. */
  configure(options: DescribeConfigureOptions): void {
    this.assertOpen('describe.configure()');
    const scope = this.currentGroup;
    const parallel = configuredParallel(options, scope === undefined ? this.fileParallel : scope.parallel, scope?.serial === true);
    if (parallel === undefined) return;
    // A module the file imports may configure it: that makes it a registrar.
    reportRegistrar(this.moduleFile);
    if (scope === undefined) this.fileParallel = parallel;
    else scope.parallel = parallel;
  }

  registerHook(hook: HookDeclaration): void {
    this.assertOpen(`${hook.kind}()`);
    if (typeof hook.fn !== 'function') {
      throw new CollectionError(`${hook.kind} hook must be a function`);
    }
    const source = captureSource(this.moduleFile, this.scriptCache);
    this.hooks.push({
      ...hook,
      names: fixtureNames(hook.fn, describeUser(hook), source),
      source,
      group: this.currentGroup,
      declarationIndex: this.declarationCounter,
    });
    this.declarationCounter += 1;
  }
}

/**
 * The truthiness of a `skipIf` or `runIf` condition. A Promise is always
 * truthy, so an unawaited async check would decide nothing; it throws.
 */
function readCondition(api: string, condition: unknown): boolean {
  if (isPromiseLike(condition)) {
    throw new CollectionError(`${api} got a Promise as its condition; await it before the call`);
  }
  return Boolean(condition);
}

function isPromiseLike(value: unknown): value is PromiseLike<unknown> {
  return (
    typeof value === 'object' &&
    value !== null &&
    typeof (value as { then?: unknown }).then === 'function'
  );
}

/** Canonical group-tree walk: the enclosing groups of a node, outermost first. */
export function groupChain(group: GroupNode | undefined): GroupNode[] {
  const chain: GroupNode[] = [];
  for (let node = group; node !== undefined; node = node.parent) {
    chain.unshift(node);
  }
  return chain;
}

/** Group titles along the chain, outermost first. */
export function groupTitles(group: GroupNode | undefined): string[] {
  return groupChain(group).map((node) => node.title);
}

/** The tags along the describe chain and the test's own, outermost first, each once. */
function declaredTags(group: GroupNode | undefined, options: TestOptions): string[] {
  const layers = [...groupChain(group).map((node) => node.options), options];
  return [...new Set(layers.flatMap((layer) => layer.tags ?? []))];
}

/**
 * A suite scope: a describe group, or `undefined` for the file scope. Scopes
 * are the registration's own group nodes, so two sibling groups that happen
 * to share a title stay two scopes with their own hooks.
 */
export type Scope = GroupNode | undefined;

/** The suite scopes `test` is in, outermost first: the file scope, then each describe group around it. */
export function scopeChain(test: Pick<RegisteredTest, 'group'>): Scope[] {
  return [undefined, ...groupChain(test.group)];
}

/**
 * The hooks that apply to `test`, of every kind: those of each scope it is
 * in, outermost scope first, each scope's in declaration order, wherever in
 * the file a scope's hooks were declared relative to the test.
 */
export function hooksFor(registration: Pick<ModuleRegistration, 'hooks'>, test: Pick<RegisteredTest, 'group'>): RegisteredHook[] {
  return scopeChain(test).flatMap((scope) => registration.hooks.filter((hook) => hook.group === scope));
}

/** Finds the outermost serial group enclosing a node, if any. */
export function outermostSerialGroup(group: GroupNode | undefined): GroupNode | undefined {
  return groupChain(group).find((node) => node.serial);
}

/** The keys `test()` takes. */
const TEST_OPTION_KEYS: readonly string[] = Object.keys({
  timeout: true,
  retries: true,
  tags: true,
  skip: true,
  fail: true,
  only: true,
  platforms: true,
  targets: true,
  session: true,
  sessions: true,
  agentContext: true,
  agent: true,
  trace: true,
  video: true,
  failOnAppError: true,
} satisfies Record<keyof TestOptions, true>);

/** The keys `test.setup()` takes beside `sessions`, which registration lifts out first. */
const SETUP_OPTION_KEYS: readonly string[] = Object.keys({
  timeout: true,
  retries: true,
  tags: true,
  platforms: true,
  targets: true,
  agentContext: true,
  agent: true,
  trace: true,
  video: true,
  failOnAppError: true,
} satisfies Record<Exclude<keyof SetupOptions, 'sessions'>, true>);

/** The keys `test.describe()` takes. */
const DESCRIBE_OPTION_KEYS: readonly string[] = Object.keys({
  timeout: true,
  retries: true,
  tags: true,
  skip: true,
  fail: true,
  platforms: true,
  targets: true,
  session: true,
  sessions: true,
  agentContext: true,
  agent: true,
  trace: true,
  video: true,
  failOnAppError: true,
  serial: true,
  parallel: true,
  only: true,
} satisfies Record<keyof DescribeOptions, true>);

/** The option a `describe` variant sets on its group: `describe.fail` sets `fail`, `describe.only` sets `only`. */
type GroupMark = 'fail' | 'only';

/**
 * The checks tests and groups share: only the option `keys` the call takes,
 * so a misspelled `timout` fails instead of leaving the default in place,
 * and each known option's value.
 */
function validateCommonOptions(options: TestOptions | DescribeOptions, label: string, keys: readonly string[]): void {
  if (Object.hasOwn(options, 'requires')) {
    throw new CollectionError(`${label}: requires was removed; scope the test to targets with platforms, e.g. platforms: ['web']`);
  }
  const unknown = unknownKeyMessage(label, options, keys);
  if (unknown !== undefined) throw new CollectionError(unknown);
  if (options.only !== undefined && typeof options.only !== 'boolean') {
    throw new CollectionError(`${label}: only must be true or false, got ${describeValue(options.only)}`);
  }
  if (options.failOnAppError !== undefined && typeof options.failOnAppError !== 'boolean') {
    throw new CollectionError(`${label}: failOnAppError must be true or false, got ${describeValue(options.failOnAppError)}`);
  }
  if (options.timeout !== undefined) {
    if (!Number.isSafeInteger(options.timeout) || options.timeout <= 0) {
      throw new CollectionError(`${label}: timeout must be a positive safe integer`);
    }
    if (options.timeout > MAX_TIMER_MS) {
      throw new CollectionError(`${label}: timeout must be at most ${MAX_TIMER_MS} milliseconds, got ${options.timeout}`);
    }
  }
  if (options.retries !== undefined) {
    if (!Number.isInteger(options.retries) || options.retries < 0 || options.retries > 10) {
      throw new CollectionError(`${label}: retries must be an integer from 0 through 10`);
    }
  }
  if (options.agent !== undefined) validateAgentOption(options.agent, label);
  if (options.tags !== undefined) validateTagsOption(options.tags, label);
  if (options.targets !== undefined) validateTargetsOption(options.targets, label);
  if ('sessions' in options && options.sessions !== undefined) validateSessionsOption(options.sessions, label);
  for (const kind of ['trace', 'video'] as const) {
    const mode = options[kind];
    if (mode !== undefined && !isRecordingMode(mode)) {
      const legacy = kind === 'trace' ? legacyTraceSpelling(mode) : undefined;
      throw new CollectionError(
        legacy === undefined
          ? `${label}: ${kind} must be one of ${RECORDING_MODES.join(', ')}, got ${describeValue(mode)}`
          : `${label}: trace ${legacy.was} is the old spelling of trace: '${legacy.mode}'; the modes are ${RECORDING_MODES.join(', ')}`,
      );
    }
  }
}

/**
 * `tags` lists distinct tag names, checked here beside `timeout`, `retries`,
 * and `agent`. Unchecked, the mistake is silent: a bare string is iterable,
 * so `tags: 'smoke'` would register the tags `s`, `m`, `o`, `k`, `e` and
 * `--tag smoke` would never select the test.
 */
function validateTagsOption(tags: unknown, label: string): void {
  if (!Array.isArray(tags)) {
    throw new CollectionError(
      `${label}: tags must be a list of tag names, e.g. tags: ['smoke'], got ${describeValue(tags)}`,
    );
  }
  const seen = new Set<string>();
  for (const tag of tags) {
    if (!isTagName(tag)) {
      throw new CollectionError(
        `${label}: every tag must be a non-blank string with no comma and no leading or trailing whitespace, got ${describeValue(tag)}`,
      );
    }
    if (seen.has(tag)) throw new CollectionError(`${label}: tags lists ${JSON.stringify(tag)} twice`);
    seen.add(tag);
  }
}

/**
 * `targets` lists target names. An empty list would keep the test off every
 * target, so it is refused; `skip` says that. Whether the config declares
 * each name is checked at selection, where the config is known.
 */
function validateTargetsOption(targets: unknown, label: string): void {
  if (!Array.isArray(targets) || targets.length === 0) {
    throw new CollectionError(
      `${label}: targets must be a non-empty list of target names, e.g. targets: ['chromium'], got ${describeValue(targets)}`,
    );
  }
  for (const name of targets) {
    if (typeof name !== 'string' || name === '') {
      throw new CollectionError(`${label}: every entry of targets must be the name of a configured target, got ${describeValue(name)}`);
    }
  }
  if (new Set(targets).size !== targets.length) {
    throw new CollectionError(`${label}: targets lists each name once`);
  }
}

/**
 * `sessions` lists the saved sessions the test starts more contexts from
 * (`launch({ session })`), by the names setup tests declare.
 */
function validateSessionsOption(sessions: unknown, label: string): void {
  if (!Array.isArray(sessions)) {
    throw new CollectionError(`${label}: sessions must be a list of session names, e.g. sessions: ['reviewer'], got ${describeValue(sessions)}`);
  }
  for (const name of sessions) {
    if (typeof name !== 'string' || !SESSION_NAME_PATTERN.test(name)) {
      throw new CollectionError(`${label}: every entry of sessions must be the name of a session a setup test saves (1 through 128 ASCII letters, numbers, "_", "-", or "."), got ${describeValue(name)}`);
    }
  }
  if (new Set(sessions).size !== sessions.length) {
    throw new CollectionError(`${label}: sessions lists each name once`);
  }
}

/**
 * A tag name is whatever `--tag` can spell back: the flag splits its values
 * on commas and trims them, so a name holds no comma and no leading or
 * trailing whitespace. Inner spaces are fine (`'Login Form'`, quoted).
 */
function isTagName(tag: unknown): tag is string {
  return typeof tag === 'string' && tag !== '' && tag.trim() === tag && !tag.includes(',');
}

/** `agent` names one configured agent, or lists several distinct ones to run the test once each. */
function validateAgentOption(agent: unknown, label: string): void {
  if (typeof agent === 'string') {
    if (agent === '') throw new CollectionError(`${label}: agent must be the name of a configured agent`);
    return;
  }
  if (!Array.isArray(agent) || agent.length === 0) {
    throw new CollectionError(
      `${label}: agent must be the name of a configured agent, or a non-empty list of names`,
    );
  }
  for (const name of agent) {
    if (typeof name !== 'string' || name === '') {
      throw new CollectionError(`${label}: every entry of agent must be the name of a configured agent`);
    }
  }
  if (new Set(agent).size !== agent.length) {
    throw new CollectionError(`${label}: agent lists each name once`);
  }
}

function insideSerial(group: GroupNode | undefined): boolean {
  return outermostSerialGroup(group) !== undefined;
}

function validateTestOptions(options: TestOptions, group: GroupNode | undefined, kind: 'test' | 'setup'): void {
  if (kind === 'setup') validateCommonOptions(options, 'setup options', SETUP_OPTION_KEYS);
  else validateCommonOptions(options, 'test options', TEST_OPTION_KEYS);
  validateFailOption(options.fail, 'test options');
  if (insideSerial(group)) {
    const forbidden: (keyof TestOptions)[] = ['retries', 'trace', 'video', 'session', 'sessions', 'platforms', 'targets', 'skip', 'fail', 'only'];
    for (const key of forbidden) {
      if (options[key] !== undefined) {
        throw new CollectionError(
          `test option "${key}" cannot be overridden inside a serial group; it belongs to the unit`,
        );
      }
    }
  }
}

function validateFailOption(fail: unknown, label: string): void {
  if (fail !== undefined && typeof fail !== 'boolean' && typeof fail !== 'string') {
    throw new CollectionError(`${label}: fail must be true, false, or a reason string, got ${describeValue(fail)}`);
  }
}

function validateDescribeOptions(options: DescribeOptions, parent: GroupNode | undefined, mark: GroupMark | undefined): void {
  validateCommonOptions(options, 'describe options', DESCRIBE_OPTION_KEYS);
  validateFailOption(options.fail, 'describe options');
  if (options.serial === true && insideSerial(parent)) {
    throw new CollectionError('nested serial groups are collection errors');
  }
  // Focus inside a serial group would run part of a unit; the serial group itself can be focused.
  if ((mark === 'only' || options.only !== undefined) && insideSerial(parent)) {
    throw new CollectionError('describe option "only" cannot be set inside a serial group, which runs as one unit; focus the serial group instead');
  }
  // A serial group's members cannot be marked expected to fail, so neither can the group.
  if ((mark === 'fail' || options.fail !== undefined) && (options.serial === true || insideSerial(parent))) {
    throw new CollectionError('describe option "fail" cannot be set on or inside a serial group, which runs as one unit');
  }
  if (options.serial === true && groupChain(parent).some((group) => expectedFailureOption(group.options.fail) !== undefined)) {
    throw new CollectionError('a serial group cannot sit inside a group marked fail; its members cannot be expected to fail');
  }
  // A describe scoped to other targets would leave the unit with a hole on the rest.
  if (options.targets !== undefined && insideSerial(parent)) {
    throw new CollectionError('describe option "targets" cannot be set inside a serial group, which runs as one unit; set it on the serial group or a group around it');
  }
  // A session whose setup failed skips the tests that use it, which would leave the unit with a hole.
  if (options.sessions !== undefined && insideSerial(parent)) {
    throw new CollectionError('describe option "sessions" cannot be set inside a serial group, which runs as one unit; set it on the serial group or a group around it');
  }
  // The serial group records as one unit, so a describe inside it cannot choose its own recordings.
  for (const kind of ['trace', 'video'] as const) {
    if (options[kind] !== undefined && insideSerial(parent)) {
      throw new CollectionError(`describe option "${kind}" cannot be set inside a serial group; set it on the serial group or a group around it`);
    }
  }
}

/**
 * The active collector lives on globalThis because a test module may import a
 * copy of e2e other than the runner's and must still reach the runner's
 * collector instance.
 */
const collectorSlot = realmSlot<Collector>('e2e.activeCollector.v1');

/**
 * Runs `load` with a fresh collector active and returns everything it
 * registered. `moduleFile` is the absolute path of the module `load` imports;
 * a test's source prefers a frame in that file. `redactTitle` is applied to
 * every test and describe title as it registers, so a secret a title spells
 * out never reaches a test id, a report, or a path derived from either; the
 * runner passes the static secrets of the config (`staticSecretLedger`), the
 * same in every process, so ids agree across them.
 */
export async function collectModule(
  load: () => Promise<unknown>,
  moduleFile?: string,
  redactTitle: (title: string) => string = (title) => title,
  activeConfig?: ActiveConfigContext,
): Promise<ModuleRegistration> {
  if (collectorSlot.get(globalThis) !== undefined) {
    throw new CollectionError('collection is already in progress');
  }
  const collector = new Collector(moduleFile, redactTitle, activeConfig);
  collectorSlot.set(globalThis, collector);
  try {
    await load();
  } finally {
    collectorSlot.delete(globalThis);
    collector.clearCache();
  }
  return collector.close();
}

function requireCollector(api: string): Collector {
  const collector = collectorSlot.get(globalThis);
  if (collector === undefined) {
    throw new CollectionError(
      `${api} can only be called while a test module is being collected by the e2e runner`,
    );
  }
  return collector;
}

const PACKAGE_ROOT = path.dirname(path.dirname(path.dirname(fileURLToPath(import.meta.url))));
/**
 * The runner's own source roots, whose frames are never a test's location.
 * `dist/` is where the published module runs; `src/` is where it runs in this
 * repository.
 */
const RUNNER_ROOTS = ['src', 'dist'].map((dir) => `${path.join(PACKAGE_ROOT, dir)}${path.sep}`);
const NODE_MODULES_SEGMENT = /[\\/]node_modules[\\/]/;

/**
 * `at name (location:line:column)` or `at location:line:column`, either one
 * after `async` for an awaiting caller. JavaScriptCore (Bun) can leave the
 * column out of a module's top-level frame.
 */
const STACK_FRAME = /^at (?:async )?(?:[^(]*? \()?(.+?):(\d+)(?::(\d+))?\)?$/;

/**
 * Matches Node.js's built-in `Error.prepareStackTrace` wrapper (`lib/internal/errors.js`),
 * which delegates directly to V8/Node's default formatter rather than installing user formatting.
 */
const DEFAULT_PREPARE_STACK_TRACE = /^function ErrorPrepareStackTrace\(\s*error\s*,\s*trace\s*\)\s*\{\s*return (?:internalPrepareStackTrace|formatStackTrace)\(\s*error\s*,\s*trace\s*\);\s*\}$/;

/** Cached verified reference to Node.js's built-in `ErrorPrepareStackTrace` wrapper. */
let verifiedDefaultPrepareStackTrace: typeof Error.prepareStackTrace;

/**
 * Whether `Error.prepareStackTrace` is unset or still Node.js's built-in
 * default wrapper. Any custom formatter (installed before or after this module
 * loads, e.g. via `--import` preload) returns `false` so registration falls
 * back to `userFramesSlow()` and honors the custom formatter.
 */
function usesDefaultStackFormatter(): boolean {
  const prepare = Error.prepareStackTrace;
  if (prepare === undefined) return true;
  if (prepare === verifiedDefaultPrepareStackTrace) return true;
  if (typeof prepare !== 'function') return false;
  // Inspect Function.prototype.toString rather than capturing at module load so
  // a pre-import custom formatter is never accepted as default, reject callable
  // Proxies and throwing `.name` getters, then cache the verified native reference.
  try {
    if (types.isProxy(prepare) || prepare.name !== 'ErrorPrepareStackTrace') return false;
    if (DEFAULT_PREPARE_STACK_TRACE.test(Function.prototype.toString.call(prepare))) {
      verifiedDefaultPrepareStackTrace = prepare;
      return true;
    }
  } catch {
    return false;
  }
  return false;
}

/**
 * Cached classification of one V8 `CallSiteObject.scriptName` for a single
 * collection, avoiding repeated URL parsing, `realPath`, and source-map
 * classification across tests and helpers.
 */
interface ScriptInfo {
  readonly file: string | undefined;
  readonly real: string | undefined;
  readonly runner: boolean;
  readonly nodeModules: boolean;
  /**
   * Source-map classification when `process.sourceMapsEnabled` is true:
   * - `'unchecked'`: not inspected yet.
   * - `'none'`: no source map exists for this script.
   * - `'same-file'`: single-source map whose resolved path equals `file`.
   * - `'runner'`: `runner` is true and every source in the map resolves under `RUNNER_ROOTS`.
   * - `'relocated'`: source map may relocate frames to another file; fall back to `userFramesSlow()`.
   */
  sourceMapState: 'unchecked' | 'none' | 'same-file' | 'runner' | 'relocated';
  sourceMap: SourceMap | undefined;
}

type ScriptCache = Map<string, ScriptInfo>;

/** User frames captured for `test.each`/`test.for`, paired with registrar metadata from the same walk. */
interface CapturedFrames {
  readonly frames: readonly SourceLocation[];
  /** Number of user frames before `MODULE_LOADER`; `undefined` if no loader frame was seen. */
  readonly loaderCut: number | undefined;
  /** Whether `frames` stopped at `MODULE_LOADER` via the synchronous `getCallSites` fast path. */
  readonly fast: boolean;
  /** Unmapped outermost file before `MODULE_LOADER`, when `hasLoader` was true during this walk. */
  readonly evaluating: { readonly file: string | undefined; readonly hasLoader: boolean };
  /** Whether `reportRegistrar` has already run for this registration call. */
  registrarReported: boolean;
}

/** Whether `file` is inside the runner's own `src/` or `dist/` roots. */
function isRunnerPath(file: string): boolean {
  return RUNNER_ROOTS.some((root) => file.startsWith(root));
}

/** Converts a `file:` URL or absolute path from a call site to a filesystem path, or `undefined`. */
function scriptPath(scriptName: string): string | undefined {
  if (scriptName.startsWith('file:')) {
    try {
      return fileURLToPath(scriptName);
    } catch {
      return undefined;
    }
  }
  return path.isAbsolute(scriptName) ? scriptName : undefined;
}

/**
 * Converts a normalized source-map `sources` or `originalSource` URL to a
 * filesystem path when it is a `file:` URL, or `undefined` for any non-`file:`
 * source so the caller falls back conservatively.
 */
function resolveMapSource(source: string): string | undefined {
  return source.startsWith('file:') ? scriptPath(source) : undefined;
}

/** Whether `SourceMap.prototype.findEntry` returned a mapped entry rather than `{}`. */
function isSourceMapping(entry: SourceMapping | object): entry is SourceMapping {
  return (
    'originalSource' in entry &&
    typeof entry.originalSource === 'string' &&
    entry.originalSource !== '' &&
    'originalLine' in entry &&
    typeof entry.originalLine === 'number' &&
    'originalColumn' in entry &&
    typeof entry.originalColumn === 'number'
  );
}

/** Classifies `map` for `info` and records whether it preserves the frame's file/runner classification. */
function inspectScriptSourceMap(info: ScriptInfo, map: SourceMap | undefined): void {
  info.sourceMap = map;
  if (map === undefined) {
    info.sourceMapState = 'none';
    return;
  }
  if (info.file === undefined) {
    info.sourceMapState = 'relocated';
    return;
  }
  // Indexed source maps (`sections`) omit `sources`; fall back when `sources` is absent.
  const rawSources: unknown = map.payload.sources;
  if (!Array.isArray(rawSources)) {
    info.sourceMapState = 'relocated';
    return;
  }
  if (info.runner) {
    // Runner `dist/` maps into `src/`: both sit inside `RUNNER_ROOTS`, so every mapped frame is still skipped.
    const allInRunner = rawSources.every((entry) => {
      if (typeof entry !== 'string') return false;
      const resolved = resolveMapSource(entry);
      return resolved !== undefined && isRunnerPath(resolved);
    });
    info.sourceMapState = allInRunner ? 'runner' : 'relocated';
    return;
  }
  const first: unknown = rawSources[0];
  if (rawSources.length === 1 && typeof first === 'string' && resolveMapSource(first) === info.file) {
    info.sourceMapState = 'same-file';
    return;
  }
  info.sourceMapState = 'relocated';
}

/** Returns cached metadata for `scriptName`, revalidating its source map when `sourceMapsEnabled` is true. */
function scriptInfo(scriptName: string, sourceMapsEnabled: boolean, cache: ScriptCache): ScriptInfo {
  let info = cache.get(scriptName);
  if (info === undefined) {
    const file = scriptPath(scriptName);
    const runner = file !== undefined && isRunnerPath(file);
    info = {
      file,
      real: file === undefined || runner ? undefined : realPath(file),
      runner,
      nodeModules: file !== undefined && NODE_MODULES_SEGMENT.test(file),
      sourceMapState: 'unchecked',
      sourceMap: undefined,
    };
    cache.set(scriptName, info);
  }
  if (sourceMapsEnabled) {
    if (scriptName === '' || scriptName.startsWith('node:')) {
      if (info.sourceMapState === 'unchecked') info.sourceMapState = 'none';
    } else {
      // A CJS module cleared from require.cache and re-required within one collection can gain or replace its source map.
      const map = findSourceMap(scriptName);
      if (info.sourceMapState === 'unchecked' || map !== info.sourceMap) {
        inspectScriptSourceMap(info, map);
      }
    }
  }
  return info;
}

/**
 * Resolves a single call site to its `SourceLocation`, calling `findEntry`
 * only when a verified same-file source map is active. Uses `findEntry` rather
 * than `findOrigin` because V8's `Error.stack` reports the entry's original
 * position verbatim without extrapolating offsets past the segment start.
 * Returns `undefined` if the mapped position cannot be verified, signaling fallback.
 */
function siteLocation(site: CallSiteObject, info: ScriptInfo, sourceMapsEnabled: boolean): SourceLocation | undefined {
  const { file } = info;
  if (file === undefined || site.lineNumber < 1 || site.columnNumber < 1) return undefined;
  if (!sourceMapsEnabled || info.sourceMapState === 'none' || info.sourceMap === undefined) {
    return { file, line: site.lineNumber, column: site.columnNumber };
  }
  const entry = info.sourceMap.findEntry(site.lineNumber - 1, site.columnNumber - 1);
  if (!isSourceMapping(entry)) {
    return { file, line: site.lineNumber, column: site.columnNumber };
  }
  const line = entry.originalLine + 1;
  const column = entry.originalColumn + 1;
  if (line < 1 || column < 1) return undefined;
  const originFile = resolveMapSource(entry.originalSource);
  if (originFile !== file) return undefined;
  return { file: originFile, line, column };
}

/**
 * Every user frame of the current stack as a source location, the async frames
 * of awaiting callers included (a test file that awaits a helper declaring
 * tests is one), at the source positions Node.js's source maps give them,
 * excluding runner and `node:` frames. Also notes how many user frames came
 * before `MODULE_LOADER` so `rowFrames` can align fast and fallback captures.
 */
function userFramesSlow(): { readonly frames: SourceLocation[]; readonly loaderCut: number | undefined } {
  // The default limit of 10 frames cuts the test file's frame off a stack
  // that reaches the runner through a helper, a describe, and `test.each`.
  const limit = Error.stackTraceLimit;
  Error.stackTraceLimit = Infinity;
  let stack: string;
  try {
    stack = new Error().stack ?? '';
  } finally {
    Error.stackTraceLimit = limit;
  }
  const frames: SourceLocation[] = [];
  let loaderCut: number | undefined;
  for (const line of stack.split('\n').slice(1)) {
    const text = line.trim();
    const match = STACK_FRAME.exec(text);
    if (match === null) continue;
    const raw = match[1]!;
    if (loaderCut === undefined && raw.startsWith(MODULE_LOADER)) {
      loaderCut = frames.length;
      continue;
    }
    // An ES module names itself by URL, the loader's cache-busting query included; a mapped frame or CommonJS by path.
    const file = raw.startsWith('file:') ? fileURLToPath(raw) : raw;
    // A runtime's own code is no file: Bun names its builtins `native`.
    if (!path.isAbsolute(file) || isRunnerPath(file) || file.startsWith('node:')) continue;
    frames.push({ file, line: Number(match[2]), column: Number(match[3] ?? 1) });
  }
  return { frames, loaderCut };
}

/** Picks the winning declaration location from already-filtered user frames. */
function selectSource(moduleFile: string | undefined, frames: readonly SourceLocation[]): SourceLocation | undefined {
  let inModule: SourceLocation | undefined;
  let outsideModule: SourceLocation | undefined;
  for (const location of frames) {
    const { file } = location;
    const own = moduleFile !== undefined && (file === moduleFile || realPath(file) === moduleFile);
    if (own) inModule ??= location;
    else if (!NODE_MODULES_SEGMENT.test(file)) outsideModule ??= location;
  }
  return inModule ?? outsideModule;
}

/**
 * Where a test was declared, read off the stack of its `test()` call. The
 * innermost frame in the module being collected wins, so a test declared
 * through a project helper (`dashboardTest()` in `support/test.ts`) points at
 * the helper's call in the test file. When no frame is in that module (the
 * file imports a module that declares the tests), the innermost frame outside
 * the runner and outside `node_modules` stands. The runner's own frames,
 * whether source maps relocate them to `src/` or not, and an installed
 * package's frames are never a test's location.
 *
 * Uses a single `util.getCallSites` walk on Node.js to find both the
 * declaration site and the evaluating module (for registrar tracking), falling
 * back to `userFramesSlow()` whenever async frames, Bun, deep stacks, cross-file
 * source maps, or dynamic `await import()` could change the winner.
 */
function captureSource(
  moduleFile: string | undefined,
  cache?: ScriptCache,
  captured?: CapturedFrames,
): SourceLocation | undefined {
  if (captured !== undefined) {
    if (!captured.registrarReported) {
      captured.registrarReported = true;
      if (captured.evaluating.hasLoader) reportRegistrarFile(moduleFile, captured.evaluating.file);
      else reportRegistrar(moduleFile);
    }
    return selectSource(moduleFile, captured.frames);
  }
  if (!onBun && usesDefaultStackFormatter()) {
    const activeCache = cache ?? new Map<string, ScriptInfo>();
    const sites = getCallSites(DIRECT_FRAMES, { sourceMap: false });
    const sourceMapsEnabled = process.sourceMapsEnabled;
    let hasLoader = false;
    let outermostFile: string | undefined;
    let inModuleSite: CallSiteObject | undefined;
    let inModuleInfo: ScriptInfo | undefined;
    let outsideModuleSite: CallSiteObject | undefined;
    let outsideModuleInfo: ScriptInfo | undefined;
    let sourceMapMismatch = false;
    for (const site of sites) {
      const { scriptName } = site;
      if (scriptName.startsWith(MODULE_LOADER)) {
        hasLoader = true;
        break;
      }
      const info = scriptInfo(scriptName, sourceMapsEnabled, activeCache);
      if (info.file !== undefined) outermostFile = info.file;
      if (sourceMapsEnabled && info.sourceMapState === 'relocated') {
        if (inModuleSite === undefined && (moduleFile !== undefined || outsideModuleSite === undefined)) {
          sourceMapMismatch = true;
        }
        continue;
      }
      if (info.file === undefined || info.runner) continue;
      const own = moduleFile !== undefined && (info.file === moduleFile || info.real === moduleFile);
      if (own) {
        if (inModuleSite === undefined) {
          inModuleSite = site;
          inModuleInfo = info;
        }
      } else if (!info.nodeModules && outsideModuleSite === undefined) {
        outsideModuleSite = site;
        outsideModuleInfo = info;
      }
    }
    if (hasLoader) reportRegistrarFile(moduleFile, outermostFile);
    else reportRegistrar(moduleFile);
    if (hasLoader && !sourceMapMismatch) {
      // With `moduleFile` set, never return `outsideModuleSite` on the fast path:
      // a test file doing `await import('./registrar.ts')` has an async `moduleFile`
      // caller above `MODULE_LOADER` that `getCallSites` cannot see and `userFramesSlow()` prefers.
      const winnerSite = moduleFile !== undefined ? inModuleSite : outsideModuleSite;
      const winnerInfo = moduleFile !== undefined ? inModuleInfo : outsideModuleInfo;
      if (winnerSite !== undefined && winnerInfo !== undefined) {
        const location = siteLocation(winnerSite, winnerInfo, sourceMapsEnabled);
        if (location !== undefined) return location;
      }
    }
    return selectSource(moduleFile, userFramesSlow().frames);
  }
  reportRegistrar(moduleFile);
  return selectSource(moduleFile, userFramesSlow().frames);
}

/**
 * Captures user frames (excluding runner and `node:` frames) for `test.each` /
 * `test.for` in a single `util.getCallSites` walk on Node.js when the stack
 * reaches `MODULE_LOADER` synchronously with only same-file source maps and
 * (when `moduleFile` is set) a frame inside `moduleFile`. Falls back to
 * `userFramesSlow()` on any ambiguity while retaining registrar metadata.
 */
function userFramesFast(moduleFile: string | undefined, cache?: ScriptCache): CapturedFrames {
  if (!onBun && usesDefaultStackFormatter()) {
    const activeCache = cache ?? new Map<string, ScriptInfo>();
    const sites = getCallSites(DIRECT_FRAMES, { sourceMap: false });
    const sourceMapsEnabled = process.sourceMapsEnabled;
    let hasLoader = false;
    let outermostFile: string | undefined;
    let hasInModule = false;
    let sourceMapMismatch = false;
    const candidates: Array<{ readonly site: CallSiteObject; readonly info: ScriptInfo }> = [];
    for (const site of sites) {
      const { scriptName } = site;
      if (scriptName.startsWith(MODULE_LOADER)) {
        hasLoader = true;
        break;
      }
      const info = scriptInfo(scriptName, sourceMapsEnabled, activeCache);
      if (info.file !== undefined) outermostFile = info.file;
      if (sourceMapsEnabled && info.sourceMapState === 'relocated') {
        sourceMapMismatch = true;
        continue;
      }
      if (info.file === undefined || info.runner) continue;
      if (moduleFile !== undefined && (info.file === moduleFile || info.real === moduleFile)) {
        hasInModule = true;
      }
      candidates.push({ site, info });
    }
    const evaluating = { file: outermostFile, hasLoader };
    if (hasLoader && !sourceMapMismatch && (moduleFile === undefined ? candidates.length > 0 : hasInModule)) {
      const frames: SourceLocation[] = [];
      let allMapped = true;
      for (const { site, info } of candidates) {
        const location = siteLocation(site, info, sourceMapsEnabled);
        if (location === undefined) {
          allMapped = false;
          break;
        }
        frames.push(location);
      }
      if (allMapped) {
        return { frames, loaderCut: frames.length, fast: true, evaluating, registrarReported: false };
      }
    }
    const slow = userFramesSlow();
    return { frames: slow.frames, loaderCut: slow.loaderCut, fast: false, evaluating, registrarReported: false };
  }
  const slow = userFramesSlow();
  return {
    frames: slow.frames,
    loaderCut: slow.loaderCut,
    fast: false,
    evaluating: { file: undefined, hasLoader: false },
    registrarReported: false,
  };
}

/** Whether two caller stacks match frame for frame. */
function callersEqual(a: readonly SourceLocation[], b: readonly SourceLocation[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    const left = a[i];
    const right = b[i];
    if (left === undefined || right === undefined) return false;
    if (left.file !== right.file || left.line !== right.line || left.column !== right.column) return false;
  }
  return true;
}

/**
 * The frames a `test.each` or `test.for` row reads its source from. V8 and
 * JavaScriptCore place `test.each(rows)(title, fn)` at its second call, the
 * `])(` line of a table that wraps; the rows take the table's own call,
 * `opened`, when both calls come from the same function call in the same
 * file. A table made in a helper or another module keeps the second call's.
 */
function rowFrames(opened: CapturedFrames, current: CapturedFrames): CapturedFrames {
  const opening = opened.frames[0];
  const call = current.frames[0];
  if (opening === undefined || call === undefined || opening.file !== call.file) return current;
  let openingCallers: readonly SourceLocation[];
  let callers: readonly SourceLocation[];
  if (opened.fast === current.fast) {
    openingCallers = opened.frames.slice(1);
    callers = current.frames.slice(1);
  } else if (opened.loaderCut !== undefined) {
    // A slow capture with user frames past `MODULE_LOADER` has outer callers
    // that a fast capture stopped before; keep the invocation site instead of discarding them.
    if (
      opened.frames.length > opened.loaderCut ||
      (current.loaderCut !== undefined && current.frames.length > current.loaderCut)
    ) {
      return current;
    }
    // A table opened before top-level `await` has `loaderCut`, while the
    // post-`await` invocation runs in a microtask whose stack may omit `MODULE_LOADER`.
    openingCallers = opened.frames.slice(1, opened.loaderCut);
    callers = current.loaderCut === undefined ? current.frames.slice(1) : current.frames.slice(1, current.loaderCut);
  } else {
    return current;
  }
  return callersEqual(callers, openingCallers)
    ? { ...current, frames: [opening, ...current.frames.slice(1)] }
    : current;
}

/** Reports an already-identified evaluating module as a registrar when it is imported by `moduleFile`. */
function reportRegistrarFile(moduleFile: string | undefined, file: string | undefined): void {
  const report = registrarModuleSlot.get(globalThis);
  if (moduleFile === undefined || report === undefined) return;
  if (file === undefined || file === moduleFile || realPath(file) === moduleFile) return;
  if (!NODE_MODULES_SEGMENT.test(file) && !isRunnerPath(file)) report(file);
}

/**
 * Reports the module evaluating now as a registrar (`registrar-modules.ts`)
 * when it is one the collected module imports: the next import of a test
 * file finds it evaluated already, and would get none of what it registers.
 */
function reportRegistrar(moduleFile: string | undefined): void {
  const report = registrarModuleSlot.get(globalThis);
  if (moduleFile === undefined || report === undefined) return;
  reportRegistrarFile(moduleFile, evaluatingModule());
}

function normalizeArgs<Fn extends TestBody | EachFn<unknown[]>>(
  optionsOrFn: TestOptions | Fn,
  maybeFn: Fn | undefined,
): { options: TestOptions; fn: Fn } {
  if (typeof optionsOrFn === 'function') {
    return { options: {}, fn: optionsOrFn };
  }
  if (maybeFn === undefined) throw new CollectionError('test body function is required');
  return { options: optionsOrFn, fn: maybeFn };
}

/**
 * Checks one `test.extend()` argument against the chain it extends. What
 * each function names is validated here, at import time, so a cycle or a
 * scope that cannot be fails the file before any attempt runs; the engine's
 * own fixtures are only known per target and are checked when a test that
 * runs there is selected (`assertFixtureUse`). A name the chain or the
 * target already has extends that fixture.
 */
function validateFixtureDefinitions(
  definitions: unknown,
  chain: readonly FixtureDefinition[],
): FixtureDefinition[] {
  if (
    typeof definitions !== 'object' ||
    definitions === null ||
    Array.isArray(definitions) ||
    (Object.getPrototypeOf(definitions) !== Object.prototype &&
      Object.getPrototypeOf(definitions) !== null)
  ) {
    throw new CollectionError(
      'test.extend() takes a plain object of fixture definitions, one function per fixture name',
    );
  }
  const added: FixtureDefinition[] = [];
  const layer = (chain.at(-1)?.layer ?? -1) + 1;
  const collector = collectorSlot.get(globalThis);
  // The innermost frame outside the runner: the `test.extend()` call itself, wherever a test file imports it from.
  const source = captureSource(undefined, collector?.scriptCache);
  const identify = fixtureIdentities(collector, source);
  for (const [name, fn] of Object.entries(definitions)) {
    if (name === '') throw new CollectionError('test.extend(): a fixture name must not be empty');
    const definition = fixtureDefinition(name, fn);
    const names = fixtureNames(definition.fn, describeFixture(name, definition.scope), source);
    added.push({ name, ...definition, names, layer, source, identity: identify(name) });
  }
  checkDeclaredFixtures([...chain, ...added], added);
  return added;
}

/** The function, scope, and `auto` of one `test.extend()` entry: `fn`, or `[fn, { scope, auto }]`. */
function fixtureDefinition(name: string, entry: unknown): Pick<FixtureDefinition, 'fn' | 'scope' | 'auto'> {
  const shape = `test.extend(): fixture "${name}" must be a function ({ ...fixtures }, use) => Promise<void>, or [fn, { scope: 'test' | 'worker', auto: boolean }]`;
  if (typeof entry === 'function') return { fn: entry as FixtureFn<object, unknown>, scope: undefined, auto: undefined };
  if (!Array.isArray(entry) || entry.length !== 2 || typeof entry[0] !== 'function') throw new CollectionError(shape);
  const options: unknown = entry[1];
  if (typeof options !== 'object' || options === null || Array.isArray(options)) throw new CollectionError(shape);
  const unknown = unknownKeyMessage(`test.extend(): fixture "${name}" options`, options, ['scope', 'auto']);
  if (unknown !== undefined) throw new CollectionError(unknown);
  const { scope, auto } = options as { scope?: unknown; auto?: unknown };
  if (scope !== undefined && scope !== 'test' && scope !== 'worker') {
    throw new CollectionError(`test.extend(): fixture "${name}" scope must be 'test' or 'worker', got ${describeValue(scope)}`);
  }
  if (auto !== undefined && typeof auto !== 'boolean') {
    throw new CollectionError(`test.extend(): fixture "${name}" auto must be true or false, got ${describeValue(auto)}`);
  }
  return { fn: entry[0] as FixtureFn<object, unknown>, scope: scope as FixtureScope | undefined, auto };
}

/**
 * One `test` object per fixture chain. Every registration made through it
 * records the chain, so an attempt knows which fixtures it can set up; the
 * shared `test` is the empty chain.
 */
function createTestAPI(
  chain: readonly FixtureDefinition[],
  checkConfig?: (collector: Collector) => void,
): TestAPI {
  const activeCollector = (api: string): Collector => {
    const collector = requireCollector(api);
    checkConfig?.(collector);
    return collector;
  };
  /**
   * Registers one `test()` call. `api` names the caller in errors. A `skip`
   * condition comes from `skipIf`, `runIf`, or `skip`: when true, the test is
   * skipped, keeping any reason its `skip` option gives. `fixme` and `todo`
   * use their own skip cause and reason. Any registered skip rejects a test
   * in a serial group, so a file collects the same on every platform.
   * `namedBy` and `captured` are passed on to `registerTest`.
   */
  const registerOne = (
    api: string,
    skip: boolean | 'fixme' | 'todo' | undefined,
    title: string,
    given: TestOptions,
    fn: TestBody,
    namedBy?: { readonly fn: FixtureUserFn; readonly position: number },
    captured?: CapturedFrames,
  ): TestCase => {
    const collector = activeCollector(api);
    if (skip !== undefined && collector.inSerialGroup) {
      throw new CollectionError(
        `${api} cannot be used inside a serial group, which skips as one unit; ` +
          'set skip on the serial describe instead',
      );
    }
    const options = typeof skip === 'string'
      ? { ...given, skip: skip === 'fixme' ? fixmeReason() : 'todo' }
      : skip === true
        ? { ...given, skip: typeof given.skip === 'string' && given.skip !== '' ? given.skip : true }
        : given;
    const mode: TestMode = typeof skip === 'string'
      ? skip
      : options.skip ? 'skip' : 'normal';
    return collector.registerTest('test', mode, title, options, [], fn, chain, namedBy, captured);
  };
  /** The `test()` call forms. */
  const registrar = (api: string, skip?: boolean | 'fixme'): TestRegistrar<object> => (
    title: string,
    optionsOrFn: TestOptions | TestBody,
    maybeFn?: TestBody,
  ): TestCase => {
    activeCollector(api);
    const { options, fn } = normalizeArgs(optionsOrFn, maybeFn);
    return registerOne(api, skip, title, options, fn);
  };
  const testFunction = registrar('test()');

  /**
   * The `test.each` and `test.for` call forms: one `test()` per row, in row
   * order, titled from the row. `spread` passes each array row's items as
   * the body's first arguments; it is decided once for the table, like
   * Vitest and Jest, so it only applies when every row is an array.
   * Otherwise the row is the first argument. The fixtures always come last.
   */
  const eachRegistrar = (api: string, rows: readonly unknown[], spread: boolean): EachRegistrar<unknown[]> => {
    // Array.from, not every: a hole in the rows is a row too, `undefined`.
    const spreadRows = spread && Array.from(rows).every((row) => Array.isArray(row));
    const openingCollector = collectorSlot.get(globalThis);
    const opened = userFramesFast(openingCollector?.moduleFile, openingCollector?.scriptCache);
    return (
      title: string,
      optionsOrFn: TestOptions | EachFn<unknown[]>,
      maybeFn?: EachFn<unknown[]>,
    ): readonly TestCase[] => {
      const collector = activeCollector(api);
      const { options, fn: body } = normalizeArgs(optionsOrFn, maybeFn);
      if (typeof body !== 'function') throw new CollectionError('test body must be a function');
      const captured = rowFrames(opened, userFramesFast(collector.moduleFile, collector.scriptCache));
      return Array.from(rows, (row, index) => {
        const args: unknown[] = spreadRows ? [...(row as unknown[])] : [row];
        const rowTitle = typeof title === 'string' ? formatEachTitle(title, row, index) : title;
        // The row comes first, so the body names its fixtures in the parameter after it.
        return registerOne(api, undefined, rowTitle, options, (fixtures) => body(...args, fixtures), {
          fn: body,
          position: args.length,
        }, captured);
      });
    };
  };

  /**
   * The `describe()` call forms; `describe.fail` and `describe.only` mark the
   * group as if it had `fail: true` or `only: true`, so each takes no option
   * of that name.
   */
  const groupRegistrar = (api: string, mark: GroupMark | undefined): DescribeRegistrar => <Result>(
    title: string,
    optionsOrBody: DescribeOptions | (() => Result),
    maybeBody?: () => Result,
  ): void => {
    const given = typeof optionsOrBody === 'function' ? {} : optionsOrBody;
    const body = typeof optionsOrBody === 'function' ? optionsOrBody : maybeBody;
    if (body === undefined) throw new CollectionError('describe body function is required');
    const collector = activeCollector(api);
    // Non-object options reach validation untouched, exactly as describe() passes them.
    const marks = mark !== undefined && typeof given === 'object' && given !== null ? mark : undefined;
    if (marks === 'fail' && given.fail !== undefined) {
      throw new CollectionError(`${api} takes no fail option; give a reason with describe(title, { fail: 'reason' }, fn)`);
    }
    if (marks === 'only' && given.only !== undefined) {
      throw new CollectionError(`${api} takes no only option; it focuses the group already`);
    }
    collector.registerDescribe(title, given, body, api, marks);
  };
  const describe: DescribeAPI = Object.assign(groupRegistrar('describe()', undefined), {
    fail: groupRegistrar('describe.fail()', 'fail'),
    only: groupRegistrar('describe.only()', 'only'),
    configure: (options: DescribeConfigureOptions): void => activeCollector('describe.configure()').configure(options),
  });

  const api: TestAPI = Object.assign(testFunction, {
    skip(first?: string | boolean, second?: TestBody | string): TestCase | undefined {
      const call = parseModifierCall(first, second);
      if (call.kind === 'register') {
        return registrar('test.skip()', true)(call.title, call.fn as TestBody);
      }
      skipRunningTest('test.skip', call.condition, call.reason);
      return undefined;
    },
    todo(title: string, ...args: unknown[]): TestCase {
      if (args.length > 0) {
        throw new CollectionError('test.todo() takes a title only; register a test with a body through test.skip(title, fn) or test.fixme(title, fn)');
      }
      return registerOne('test.todo()', 'todo', title, {}, () => {});
    },
    fixme(first?: string | boolean, second?: TestBody | string): TestCase | undefined {
      const call = parseModifierCall(first, second);
      if (call.kind === 'register') {
        return registrar('test.fixme()', 'fixme')(call.title, call.fn as TestBody);
      }
      skipRunningTest('test.fixme', call.condition, fixmeReason(call.reason));
      return undefined;
    },
    fail(first?: string | boolean, second?: TestBody | string): TestCase | undefined {
      const call = parseModifierCall(first, second);
      if (call.kind === 'register') {
        return activeCollector('test.fail()').registerTest('test', 'normal', call.title, { fail: true }, [], call.fn as TestBody, chain);
      }
      markRunningTestExpectedToFail(call.condition, call.reason);
      return undefined;
    },
    setTimeout(timeout: number): void {
      setRunningTestTimeout(timeout);
    },
    slow(first?: string | boolean, second?: TestBody | string): void {
      const call = parseModifierCall(first, second);
      if (call.kind === 'register') {
        throw new CollectionError(
          'test.slow() takes no test: call test.slow() inside the test body to triple its timeout, or pass { timeout } as the test option',
        );
      }
      slowRunningTest(call.condition);
    },
    step: runTestStep,
    skipIf(condition: unknown): TestRegistrar<object> {
      return registrar('test.skipIf()', readCondition('test.skipIf()', condition));
    },
    runIf(condition: unknown): TestRegistrar<object> {
      return registrar('test.runIf()', !readCondition('test.runIf()', condition));
    },
    each(rows: unknown): EachRegistrar<unknown[]> {
      return eachRegistrar('test.each()', readRows('test.each()', rows), true);
    },
    for(rows: unknown): EachRegistrar<unknown[]> {
      return eachRegistrar('test.for()', readRows('test.for()', rows), false);
    },
    only(title: string, fn: TestBody): TestCase {
      return activeCollector('test.only()').registerTest('test', 'normal', title, { only: true }, [], fn, chain);
    },
    setup(title: string, options: SetupOptions, fn: TestBody): TestCase {
      if (options === undefined || !Array.isArray(options.sessions)) {
        throw new CollectionError('test.setup() requires a static sessions list');
      }
      const { sessions, ...rest } = options;
      return activeCollector('test.setup()').registerTest('setup', 'normal', title, rest, sessions, fn, chain);
    },
    describe,
    beforeEach(fn: TestBody): void {
      activeCollector('beforeEach()').registerHook({ kind: 'beforeEach', fn, fixtures: chain });
    },
    afterEach(fn: TestBody): void {
      activeCollector('afterEach()').registerHook({ kind: 'afterEach', fn, fixtures: chain });
    },
    beforeAll(fn: TestBody): void {
      activeCollector('beforeAll()').registerHook({ kind: 'beforeAll', fn, fixtures: chain });
    },
    afterAll(fn: TestBody): void {
      activeCollector('afterAll()').registerHook({ kind: 'afterAll', fn, fixtures: chain });
    },
    // Without definitions this is a type-only refinement: contributed
    // fixtures resolve from the engine at runtime, so the same object serves.
    // With definitions it is a new object, so the shared `test` never changes.
    extend(definitions?: unknown): TestAPI {
      if (definitions === undefined) return api;
      return createTestAPI([...chain, ...validateFixtureDefinitions(definitions, chain)], checkConfig);
    },
  }) as TestAPI;
  return api;
}

export const test: TestAPI = createTestAPI([]);

/**
 * Returns a `test` API tied to `config`, typed with each target's `context`,
 * `screen`, `app`, and configured `services`. Write the config with
 * `defineConfig` or `as const satisfies E2EConfig` so its target types are
 * inferred; engine-specific members live on `context` and narrow via
 * `context.platform`, `platform`, or the test's `platforms` option. Chain
 * `.extend(...)` on the result to add custom fixtures.
 */
export function createTest<
  const Config extends { readonly targets: readonly { readonly engine: Engine }[] } & InferredConfig<Config>,
>(
  config: Config,
): TestAPI<
  ConfigBase<TestFixtures, Config> & ConfigFixtures<Config, 'test'>,
  ConfigBase<WorkerFixtures, Config> & ConfigFixtures<Config, 'worker'>
> {
  const checkConfig = (collector: Collector): void => {
    const active = collector.activeConfig;
    if (active?.configPath === undefined) return;
    const passedPath = configSourceOf(config);
    if (passedPath !== undefined && realPath(passedPath) === realPath(active.configPath)) return;
    const loaded = displayPath(active.projectRoot, active.configPath);
    throw new CollectionError(
      `a fixture created with createTest(config) does not match ${loaded}; run with the config file it imports, import it with a plain path, and restart a process that already hit this error (or keep variants in one config)`,
    );
  };
  return createTestAPI([], checkConfig).extend<{}, {}, Config>();
}

/**
 * `test.describe` and the hooks as top-level imports. The per-test hooks
 * carry the core fixtures; a hook that needs a `test.extend()` fixture
 * registers through that `test`, or an engine's re-export of these.
 */
export const { describe, beforeEach, afterEach, beforeAll, afterAll } = test;
