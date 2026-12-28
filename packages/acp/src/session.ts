import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { mkdtempSync } from 'node:fs';
import { rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Readable, Writable } from 'node:stream';
import type {
  ClientContext,
  ContentBlock,
  InitializeResponse,
  NewSessionResponse,
  RequestPermissionRequest,
  RequestPermissionResponse,
  SessionConfigOption,
  SessionNotification,
  ToolCallUpdate,
  Usage,
} from '@agentclientprotocol/sdk/unstable';
import { redactSecrets, registerProviderKey, registerProviderKeys } from 'e2e/agent';
import { ConfigurationError } from 'e2e/engine';
import { serveTools, type ServedTool, type ToolResult, type ToolServer } from './mcp.ts';
import { allowsStepTool, type ToolPolicy } from './tool-identity.ts';

type AcpMethods = typeof import('@agentclientprotocol/sdk/unstable').methods;

const AUTH_REQUIRED = -32000;

const SECRET_VARIABLE = /^E2E_(?:(?:SECRET|USER)_|OAUTH_CREDENTIALS$)/i;

const STDERR_KEPT = 65_536;
const EXIT_GRACE_MS = 1_000;

export interface AgentLaunch {
  readonly command: string;
  readonly args: readonly string[];
  readonly env?: Readonly<Record<string, string>> | undefined;
  readonly model?: string | undefined;
  readonly effort?: string | undefined;
  readonly mode?: string | undefined;
  readonly sessionMeta?: Readonly<Record<string, unknown>> | undefined;
  readonly toolMeta?: Readonly<Record<string, unknown>>;
  readonly signIn?: string | undefined;
  readonly isSignInError?: (error: Error) => boolean;
  readonly toolPolicy?: (server: string, tools: ReadonlySet<string>, sessionId: string) => ToolPolicy;
  readonly loginRefused?: string | undefined;
}

export interface TurnReport {
  readonly startedAt: string;
  readonly durationMs: number;
  readonly stopReason: string;
  readonly usage?: Usage;
  readonly costUsd?: number;
  readonly text: string;
  readonly rejected: readonly string[];
  readonly ran: readonly string[];
}

interface OwnCalls {
  readonly allowed: Set<string>;
  readonly rejected: Map<string, string>;
  readonly ran: Map<string, string>;
}

export type PromptImage = NonNullable<ToolResult['image']>;

export interface AcpSession {
  prompt(text: string, images?: readonly PromptImage[]): Promise<TurnReport>;
  readonly acceptsImages: boolean;
  cancel(): void;
  close(): void;
  readonly modelId: string | undefined;
  readonly agentName: string | undefined;
  readonly serverName: string;
}

export async function startSession(
  launch: AgentLaunch,
  tools: readonly ServedTool[],
  signal: AbortSignal,
  onOwnTool: (title: string) => void,
): Promise<AcpSession> {
  signal.throwIfAborted();
  const { client, methods, ndJsonStream, PROTOCOL_VERSION } = await import('@agentclientprotocol/sdk/unstable');
  signal.throwIfAborted();
  const directory = mkdtempSync(join(tmpdir(), 'e2e-acp-'));
  const env = agentEnvironment(process.env, launch.env);
  let server: ToolServer | undefined;
  const serverName = `e2e${randomBytes(8).toString('hex')}`;
  const serving = serveTools(tools, serverName, launch.toolMeta);
  serving.catch(() => undefined);
  const toolServerFailed = serving.then(started => started.failed);
  toolServerFailed.catch(() => undefined);
  registerAgentProviderKeys(env);
  const child = spawn(launch.command, launch.args, {
    stdio: ['pipe', 'pipe', 'pipe'],
    env,
  });
  let stderr = '';
  child.stderr.setEncoding('utf8').on('data', (data: string) => {
    stderr = (stderr + data).slice(-STDERR_KEPT);
  });
  child.stdin.on('error', () => undefined);
  const exited = new Promise<never>((_, reject) => {
    child.on('error', (error: NodeJS.ErrnoException) => {
      if (error.code !== 'ENOENT') {
        reject(new Error(`could not start ${launch.command}: ${error.message}`));
        return;
      }
      reject(new Error(`ACP executable ${launch.command} was not found. Install the agent's CLI or adapter and put its executable on PATH, or set command to its absolute path. See https://e2e.com/docs/subscriptions#use-your-coding-agent`, { cause: error }));
    });
    child.on('exit', (code, exitSignal) => {
      const read = child.stderr.closed ? Promise.resolve() : once(child.stderr, 'close', { signal: AbortSignal.timeout(EXIT_GRACE_MS) }).catch(() => undefined);
      void read.then(() => reject(new Error(`the agent exited (${exitSignal ?? `code ${code}`})${stderr === '' ? '' : `: ${exitReason(stderr)}`}`)));
    });
  });
  exited.catch(() => undefined);
  let onAbort: (() => void) | undefined;
  const aborted = new Promise<never>((_, reject) => {
    onAbort = () => reject(new Error('the step ended while the agent was starting'));
    signal.addEventListener('abort', onAbort, { once: true });
  });
  aborted.catch(() => undefined);

  const ours = new Set(tools.map((tool) => tool.name));
  let policy: ToolPolicy | undefined;
  const allowsTool: AllowsTool = (call, requestMeta) =>
    policy?.allows(call, requestMeta) ?? allowsStepTool(call, requestMeta, serverName, ours);
  const calls = new Map<string, Partial<ToolCallUpdate>>();
  const turn: TurnState = { cost: undefined, text: '', own: { allowed: new Set(), rejected: new Map(), ran: new Map() } };
  const connection = client({ name: 'e2e' })
    .onRequest(methods.client.session.requestPermission, ({ params }) => answerPermission(params, calls, turn.own, allowsTool))
    .onNotification(methods.client.session.update, ({ params }) => observe(params, calls, turn, onOwnTool, allowsTool, policy?.observe))
    .connect(ndJsonStream(Writable.toWeb(child.stdin) as WritableStream<Uint8Array>, Readable.toWeb(child.stdout) as ReadableStream<Uint8Array>));
  const agent = connection.agent;
  const exitedInstead = async (error: unknown): Promise<never> => {
    if (!connection.signal.aborted || child.killed) throw error;
    if (child.exitCode === null && child.signalCode === null) {
      await once(child, 'exit', { signal: AbortSignal.timeout(EXIT_GRACE_MS) }).catch(() => {
        throw error;
      });
    }
    return exited;
  };
  const startup = <T>(step: Promise<T>): Promise<T> => Promise.race([toolServerFailed, exited, aborted, step.catch(exitedInstead)]);
  const teardown = () => {
    connection.close();
    child.stdin.end();
    child.kill('SIGTERM');
    setTimeout(() => {
      if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
    }, 3_000).unref();
    void serving.then((started) => started.close(), () => undefined);
    void rm(directory, { recursive: true, force: true }).catch(() =>
      exited
        .catch(() => rm(directory, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }))
        .catch(() => undefined),
    );
  };

  let initialize: InitializeResponse;
  let sessionId: string;
  let modelId: string | undefined;
  try {
    server = await startup(serving);
    initialize = await startup(
      agent.request(methods.agent.initialize, {
        protocolVersion: PROTOCOL_VERSION,
        clientCapabilities: { fs: { readTextFile: false, writeTextFile: false }, terminal: false },
        clientInfo: { name: 'e2e', version: '1' },
      }),
    );
    const session = await startup(
      agent.request(methods.agent.session.new, {
        cwd: directory,
        mcpServers: [initialize.agentCapabilities?.mcpCapabilities?.http === true
          ? { type: 'http', name: serverName, url: server.url, headers: [] }
          : server.stdioConfig()],
        ...(launch.sessionMeta === undefined ? {} : { _meta: { ...launch.sessionMeta } }),
      }),
    );
    sessionId = session.sessionId;
    policy = launch.toolPolicy?.(serverName, ours, sessionId);
    let configOptions = session.configOptions ?? undefined;
    const modelOption = configOptions?.find((option) => option.category === 'model' || option.id === 'model');
    if (launch.model !== undefined) {
      configOptions = await startup(setSelectOption(agent, sessionId, modelOption, 'model', launch.model, methods));
      modelId = launch.model;
    } else if (modelOption?.type === 'select') {
      const currentValue: unknown = modelOption.currentValue;
      if (currentValue !== '') modelId = typeof currentValue === 'string' ? currentValue : String(currentValue);
    }
    if (launch.effort !== undefined) {
      const effortOption = configOptions?.find((option) => option.category === 'thought_level');
      configOptions = await startup(setSelectOption(agent, sessionId, effortOption, 'reasoning effort', launch.effort, methods));
    }
    if (launch.mode !== undefined) {
      await startup(selectMode(agent, session, configOptions, launch.mode, methods));
    }
  } catch (error) {
    teardown();
    if (isAuthRequired(error) && (launch.isSignInError?.(error)
        ?? (launch.signIn !== undefined || /^(?:Authentication required|Please (?:log|sign) in)\b/i.test(error.message)))) {
      throw signedOut(launch, error);
    }
    throw withDetails(error);
  } finally {
    if (onAbort !== undefined) signal.removeEventListener('abort', onAbort);
  }

  let closed = false;
  return {
    modelId,
    serverName,
    agentName: initialize.agentInfo?.name,
    acceptsImages: initialize.agentCapabilities?.promptCapabilities?.image === true,
    async prompt(text, images = []) {
      turn.text = '';
      turn.own = { allowed: new Set(), rejected: new Map(), ran: new Map() };
      const costBefore = turn.cost;
      const started = Date.now();
      const prompt: ContentBlock[] = [{ type: 'text', text }, ...images.map((image) => ({ type: 'image' as const, ...image }))];
      const response = await Promise.race([agent.request(methods.agent.session.prompt, { sessionId, prompt }).catch(exitedInstead), toolServerFailed, exited]).catch((error: unknown) => {
        if (launch.loginRefused !== undefined && isAuthRequired(error)) {
          throw new Error(`the agent's credentials were refused: ${launch.loginRefused}`, { cause: error });
        }
        throw withDetails(error);
      });
      const costUsd = turn.cost === undefined ? undefined : turn.cost - (costBefore ?? 0);
      return {
        startedAt: new Date(started).toISOString(),
        durationMs: Date.now() - started,
        stopReason: response.stopReason,
        ...(response.usage == null ? {} : { usage: response.usage }),
        ...(costUsd === undefined ? {} : { costUsd }),
        text: turn.text,
        rejected: [...turn.own.rejected.values()],
        ran: [...turn.own.ran.values()],
      };
    },
    cancel() {
      void agent.notify(methods.agent.session.cancel, { sessionId }).catch(() => undefined);
    },
    close() {
      if (closed) return;
      closed = true;
      if (initialize.agentCapabilities?.sessionCapabilities?.close != null) {
        void agent.request(methods.agent.session.close, { sessionId }).catch(() => undefined);
      }
      teardown();
    },
  };
}

export function agentEnvironment(
  inherited: NodeJS.ProcessEnv,
  overrides: NodeJS.ProcessEnv = {},
  platform = process.platform,
): NodeJS.ProcessEnv {
  const overridden = new Set(platform === 'win32' ? Object.keys(overrides).map((name) => name.toUpperCase()) : []);
  const env = Object.fromEntries(Object.entries(inherited).filter(([name]) => !overridden.has(name.toUpperCase())));
  return Object.fromEntries(Object.entries({ ...env, ...overrides }).filter(([name]) => !SECRET_VARIABLE.test(name) && name.toUpperCase() !== 'NODE_DEBUG'));
}

export function registerAgentProviderKeys(env: NodeJS.ProcessEnv, platform = process.platform): void {
  registerProviderKeys(env);
  const windowsNames = platform === 'win32' ? Object.keys(env).toSorted() : undefined;
  for (const key of ['GEMINI_API_KEY', 'WINDSURF_API_KEY']) {
    const name = windowsNames === undefined ? key : windowsNames.find((entry) => entry.toUpperCase() === key);
    if (name !== undefined) registerProviderKey(key, env[name]);
  }
}

function withDetails(error: unknown): unknown {
  const details = detailsOf(error);
  return details === undefined ? error : new Error(`${error instanceof Error ? error.message : String(error)}: ${details}`, { cause: error });
}

function detailsOf(error: unknown): string | undefined {
  const data = typeof error === 'object' && error !== null ? (error as { data?: unknown }).data : undefined;
  const fields = typeof data === 'object' && data !== null ? (data as { details?: unknown; message?: unknown }) : undefined;
  const details = fields === undefined ? data : (fields.details ?? fields.message);
  return typeof details === 'string' && details !== '' ? details : undefined;
}

function isAuthRequired(error: unknown): error is Error {
  return error instanceof Error && 'code' in error && error.code === AUTH_REQUIRED;
}

function signedOut(launch: AgentLaunch, cause: unknown): Error {
  return new Error(`the agent is not signed in: ${launch.signIn ?? 'sign in with the agent CLI or configure its credentials. See https://e2e.com/docs/subscriptions#use-your-coding-agent'}`, { cause });
}

async function setSelectOption(
  agent: ClientContext,
  sessionId: string,
  option: SessionConfigOption | undefined,
  label: string,
  value: string,
  methods: AcpMethods,
): Promise<SessionConfigOption[]> {
  const offered = option === undefined ? [] : selectValues(option);
  if (option === undefined || !offered.includes(value)) {
    throw new ConfigurationError(
      'INVALID_CONFIG',
      `the agent does not offer ${label} ${value}${offered.length === 0 ? '' : `; it offers ${offered.join(', ')}`}`,
    );
  }
  const updated = await agent.request(methods.agent.session.setConfigOption, { sessionId, configId: option.id, value });
  return updated.configOptions;
}

async function selectMode(
  agent: ClientContext,
  session: NewSessionResponse,
  configOptions: readonly SessionConfigOption[] | undefined,
  mode: string,
  methods: AcpMethods,
): Promise<void> {
  const option = configOptions?.find((entry) => entry.category === 'mode');
  if (option !== undefined && selectValues(option).includes(mode)) {
    await agent.request(methods.agent.session.setConfigOption, { sessionId: session.sessionId, configId: option.id, value: mode });
  } else if (session.modes?.availableModes.some((entry) => entry.id === mode) === true) {
    await agent.request(methods.agent.session.setMode, { sessionId: session.sessionId, modeId: mode });
  } else {
    throw new ConfigurationError('INVALID_CONFIG', `the agent has no mode ${mode}`);
  }
}

function selectValues(option: SessionConfigOption): string[] {
  if (option.type !== 'select') return [];
  return option.options.flatMap((entry) => ('group' in entry ? entry.options.map((inner) => inner.value) : [entry.value]));
}

interface TurnState {
  cost: number | undefined;
  text: string;
  own: OwnCalls;
}

type AllowsTool = (call: Partial<ToolCallUpdate>, requestMeta?: Record<string, unknown>) => boolean;

function observe(
  { update }: SessionNotification,
  calls: Map<string, Partial<ToolCallUpdate>>,
  turn: TurnState,
  onOwnTool: (title: string) => void,
  allowsTool: AllowsTool,
  observeTool: ((call: Partial<ToolCallUpdate>) => void) | undefined,
): void {
  switch (update.sessionUpdate) {
    case 'tool_call':
    case 'tool_call_update': {
      const { sessionUpdate: _, ...fields } = update;
      const call = mergeCall(calls.get(update.toolCallId), fields);
      calls.set(update.toolCallId, call);
      const started = call.status === 'in_progress' || call.status === 'completed' || call.status === 'failed';
      const { allowed, rejected, ran: already } = turn.own;
      const ran = started && !allowed.has(update.toolCallId) && !rejected.has(update.toolCallId) && !already.has(update.toolCallId);
      if (ran && !allowsTool(call)) {
        const title = titleOf(call);
        turn.own.ran.set(update.toolCallId, title);
        onOwnTool(title);
      } else if (!rejected.has(update.toolCallId) && !already.has(update.toolCallId)) {
        observeTool?.(call);
      }
      break;
    }
    case 'agent_message_chunk':
      if (update.content.type === 'text') turn.text += update.content.text;
      break;
    case 'usage_update':
      if (update.cost != null && update.cost.currency === 'USD') turn.cost = update.cost.amount;
      break;
    default:
      break;
  }
}

function answerPermission(
  params: RequestPermissionRequest,
  calls: Map<string, Partial<ToolCallUpdate>>,
  own: OwnCalls,
  allowsTool: AllowsTool,
): RequestPermissionResponse {
  const toolCall = mergeCall(calls.get(params.toolCall.toolCallId), params.toolCall);
  const allowed = allowsTool(toolCall, params['_meta'] ?? undefined);
  if (allowed) own.allowed.add(params.toolCall.toolCallId);
  else own.rejected.set(params.toolCall.toolCallId, titleOf(toolCall));
  const kinds = allowed ? ['allow_once', 'allow_always'] : ['reject_once', 'reject_always'];
  const option = kinds.map((kind) => params.options.find((entry) => entry.kind === kind)).find((entry) => entry !== undefined);
  return option === undefined ? { outcome: { outcome: 'cancelled' } } : { outcome: { outcome: 'selected', optionId: option.optionId } };
}

function titleOf(call: Partial<ToolCallUpdate>): string {
  return call.title ?? call.kind ?? 'tool';
}

function mergeCall(
  previous: Partial<ToolCallUpdate> | undefined,
  update: Partial<ToolCallUpdate>,
): Partial<ToolCallUpdate> {
  const call = { ...previous, ...Object.fromEntries(Object.entries(update).filter(([, field]) => field != null)) };
  if (previous?.['_meta'] != null) call['_meta'] = { ...previous['_meta'], ...call['_meta'] };
  return call;
}

function exitReason(stderr: string): string {
  const written = redactSecrets(stderr.trim()).replaceAll('\r\n', '\n');
  const lastLine = written.slice(written.lastIndexOf('\n') + 1);
  const crash = /^Node\.js v\S+$/.test(lastLine) ? nodeCrashMessage(written.slice(0, -lastLine.length)) : undefined;
  return crash?.slice(0, 2000) ?? lastLine.slice(-2000);
}

function nodeCrashMessage(dump: string): string | undefined {
  const [, ...afterExcerpts] = dump.split(/^.+:\d+\n.*\n[ \t]*\^+\n/m);
  return afterExcerpts.at(-1)?.replace(/\n\S* {4,}at .*(?::\d+:\d+|<anonymous>)\S*(?: \{)?\n[^]*$/, '').trim();
}
