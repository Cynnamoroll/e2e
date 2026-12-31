import { randomUUID } from 'node:crypto';
import { homedir } from 'node:os';
import { join, sep } from 'node:path';
import { pathToFileURL } from 'node:url';
import { redactSecrets } from 'e2e/agent';
import { describe, expect, it, vi } from 'vitest';
import { z } from 'zod';
import { antigravityLaunch, devinLaunch } from '../src/native-presets.ts';
import type { ServedTool } from '../src/mcp.ts';
import { agentEnvironment, registerAgentProviderKeys, startSession, type AgentLaunch } from '../src/session.ts';
import { AGENT, cleanups, scriptedAgent } from './scripted.ts';

const scope = { server_name: '{server}' };
const observation = { ...scope, tool_name: 'observe', arguments: {} };
const tools: readonly ServedTool[] = [{
  name: 'observe',
  description: 'Read the current screen.',
  inputSchema: z.object({}),
  readOnly: true,
  openWorld: false,
  run: async () => ({ text: 'Current screen' }),
}];

function meta(name: string, args?: unknown): Record<string, unknown> {
  return { 'cognition.ai/toolName': name, ...(args === undefined ? {} : { 'cognition.ai/toolArgs': args }) };
}

async function turn(moves: unknown[], served = tools, launch?: AgentLaunch) {
  const { env, log } = scriptedAgent([moves]);
  const ownTool = vi.fn();
  const session = await startSession({ ...launch, command: process.execPath, args: [AGENT], env: { ...launch?.env, ...env } }, served, new AbortController().signal, ownTool);
  cleanups.push(() => session.close());
  return { report: await session.prompt('Read the screen.'), log: log(), ownTool, server: session.serverName };
}

describe('ACP session errors', () => {
  it.each([
    ['Please log in to use Devin. Use `/login` to authenticate again.', 'the agent is not signed in: sign in with the agent CLI or configure its credentials. See https://e2e.com/docs/subscriptions#use-your-coding-agent'],
    ['The model is temporarily unavailable.', 'The model is temporarily unavailable.'],
  ])('classifies startup error %s without inspecting the command', async (startupError, message) => {
    const launch = { command: process.execPath, args: [AGENT], env: { ACP_SESSION_ERROR: startupError } };
    await expect(startSession(launch, tools, new AbortController().signal, vi.fn())).rejects.toMatchObject({ message });
  });

  it.each(['Please log in to use Devin.', 'The model is temporarily unavailable.'])('preserves the agent error at prompt time: %s', async (message) => {
    const launch = { command: process.execPath, args: [AGENT], env: { ACP_PROMPT_ERROR: message } };
    const session = await startSession(launch, tools, new AbortController().signal, vi.fn());
    cleanups.push(() => session.close());
    await expect(session.prompt('Read the screen.')).rejects.toMatchObject({ message });
  });

  it('fails a start with stderr that arrives after the agent exits', async () => {
    const launch = { command: process.execPath, args: [AGENT], env: { ACP_STARTUP_STDERR: 'fatal: bad flag\n', ACP_STDERR_AFTER_EXIT: '1' } };
    await expect(startSession(launch, tools, new AbortController().signal, vi.fn())).rejects.toMatchObject({ message: 'the agent exited (code 3): fatal: bad flag' });
  });

  it('fails a turn with the stderr of an agent that exits during it', async () => {
    const { env } = scriptedAgent([[{ crash: 'fatal: out of memory\n' }]]);
    const session = await startSession({ command: process.execPath, args: [AGENT], env }, tools, new AbortController().signal, vi.fn());
    cleanups.push(() => session.close());
    await expect(session.prompt('Read the screen.')).rejects.toMatchObject({ message: 'the agent exited (code 4): fatal: out of memory' });
  });

  it.each([
    ['a thrown multi-line error', 'throw new Error("invalid settings:\\n  model is required")', /^the agent exited \(code 1\): Error: invalid settings:\n {2}model is required$/],
    ['a message that quotes a caret and an indented "at" line', 'throw new Error("invalid settings:\\n  ^\\n\\n    at least one model is required\\nset model")', /^the agent exited \(code 1\): Error: invalid settings:\n {2}\^\n\n {4}at least one model is required\nset model$/],
    ['a worker syntax error', 'import { Worker } from "node:worker_threads"; new Worker("import vm from \\"node:vm\\"; vm.runInThisContext(\\"const a = ;\\")", { eval: true })', /^the agent exited \(code 1\): SyntaxError: Unexpected token ';'$/],
    ['an unhandled rejection after a logged error', 'try { JSON.parse("{bad") } catch (error) { console.error(error) } Promise.reject(new TypeError("no session"))', /^the agent exited \(code 1\): TypeError: no session$/],
    ['a missing module', 'import "missing-adapter"', /^the agent exited \(code 1\): Error \[ERR_MODULE_NOT_FOUND\]: Cannot find package 'missing-adapter' imported from [^\n]+$/],
    ['a thrown value without a stack', 'throw "no login"', /^the agent exited \(code 1\): no login\n\(Use `node --trace-uncaught [^\n]+$/],
  ])('reports the error when Node crashes on %s', async (_, code, message) => {
    const launch = { command: process.execPath, args: ['--input-type=module', '-e', code] };
    await expect(startSession(launch, tools, new AbortController().signal, vi.fn())).rejects.toMatchObject({ message: expect.stringMatching(message) as string });
  });

  it('treats an empty session model as unset', async () => {
    const launch = { command: process.execPath, args: [AGENT], env: { ACP_CURRENT_MODEL: '' } };
    const session = await startSession(launch, tools, new AbortController().signal, vi.fn());
    cleanups.push(() => session.close());
    expect(session.modelId).toBeUndefined();
  });

  it('sets thought_level after model and selects mode from updated configOptions', async () => {
    const { env, log } = scriptedAgent([]);
    const launch: AgentLaunch = {
      command: process.execPath,
      args: [AGENT],
      model: 'slow',
      effort: 'xhigh',
      mode: 'effort-mode',
      env: { ...env, ACP_SLOW_EFFORTS: '1', ACP_EFFORT_MODE: '1' },
    };
    const session = await startSession(launch, tools, new AbortController().signal, vi.fn());
    cleanups.push(() => session.close());
    const configs = log().flatMap((entry) => ('config' in entry ? [entry['config']] : []));
    expect(configs).toEqual([{ model: 'slow' }, { reasoning_effort: 'xhigh' }, { mode: 'effort-mode' }]);
  });

  it('rejects an unknown reasoning effort with offered values', async () => {
    const launch = { command: process.execPath, args: [AGENT], effort: 'ultra' };
    await expect(startSession(launch, tools, new AbortController().signal, vi.fn())).rejects.toMatchObject({
      code: 'INVALID_CONFIG',
      message: 'the agent does not offer reasoning effort ultra; it offers low, medium, high',
    });
  });

  it.each([
    { name: 'initially', launch: { effort: 'high', env: { ACP_NO_EFFORT: '1' } } },
    { name: 'after model selection returns empty configOptions', launch: { model: 'slow', effort: 'high', env: { ACP_SLOW_EFFORTS: 'none' } } },
  ])('rejects reasoning effort when no thought_level option is offered $name', async ({ launch }) => {
    await expect(
      startSession({ command: process.execPath, args: [AGENT], ...launch }, tools, new AbortController().signal, vi.fn()),
    ).rejects.toMatchObject({
      code: 'INVALID_CONFIG',
      message: 'the agent does not offer reasoning effort high',
    });
  });
});

it('drops e2e authentication variables from the agent environment', () => {
  const env = agentEnvironment({
    E2E_OAUTH_CREDENTIALS: '{"openai":{"access":"secret"}}',
    e2e_oauth_credentials: '{"openai":{"access":"lower"}}',
    E2E_SECRET_KEY: 'secret',
    E2E_USER_ADMIN_PASSWORD: 'secret',
    NODE_DEBUG: 'child_process',
    E2E_PROBE_KEPT: 'kept',
  });
  expect(env).toEqual({ E2E_PROBE_KEPT: 'kept' });
});

it.each(['GEMINI_API_KEY', 'WINDSURF_API_KEY'])('redacts the effective Windows value of %s', (name) => {
  const key = `provider-key-${randomUUID()}`;
  const env = { [name.toLowerCase()]: key };
  registerAgentProviderKeys(env, 'linux');
  expect(redactSecrets(key)).toBe(key);
  registerAgentProviderKeys({ ...env, [name]: '' }, 'win32');
  expect(redactSecrets(key)).toBe(key);
  const effective = agentEnvironment({ [name]: 'inherited' }, env, 'win32');
  expect(effective).toEqual(env);
  registerAgentProviderKeys(effective, 'win32');
  expect(redactSecrets(key)).toBe(`<secret:${name}>`);
});

describe('Devin preset MCP wrapper metadata', () => {
  it('accepts discovery and tool calls on the step server', async () => {
    const { report, log, ownTool } = await turn([
      { ran: 'list servers', meta: meta('mcp_list_servers', {}) },
      { ran: 'list tools', rawInput: scope, meta: { 'cognition.ai/inferenceToolName': 'mcp_list_tools' }, updateMeta: { 'cognition.ai/mcpResultMeta': {} } },
      { ran: 'read resource', meta: meta('mcp_read_resource', { ...scope, resource_uri: 'mcp://status' }) },
      { own: 'approve observation', kind: 'execute', requestMeta: meta('mcp_call_tool', observation), status: 'completed' },
      { own: 'approve a direct MCP tool', meta: { ...meta('mcp__{server}__observe'), 'cognition.ai/inferenceToolName': 'mcp__{server}__observe' }, rawInput: {}, status: 'completed' },
      { ran: 'observe', kind: 'execute', rawInput: observation, meta: meta('mcp_call_tool') },
      { call: 'observe' },
    ], tools, devinLaunch({}));
    expect(log).toContainEqual({ permission: 'approve observation', outcome: { outcome: 'selected', optionId: 'yes' } });
    expect(log).toContainEqual({ permission: 'approve a direct MCP tool', outcome: { outcome: 'selected', optionId: 'yes' } });
    expect(log).toContainEqual(expect.objectContaining({ call: 'observe', result: expect.objectContaining({ content: [{ type: 'text', text: 'Current screen' }] }) }));
    expect(report.ran).toEqual([]);
    expect(report.rejected).toEqual([]);
    expect(ownTool).not.toHaveBeenCalled();
  });

  it('flags unapproved built-ins, text claims, and discovery or calls with the wrong scope', async () => {
    const moves = [
      { ran: 'another server', meta: meta('mcp_call_tool', { ...observation, server_name: 'other' }) },
      { ran: 'unknown tool', meta: meta('mcp_call_tool', { ...observation, tool_name: 'unknown' }) },
      { ran: 'list with an argument', meta: meta('mcp_list_servers', { server_name: 'other' }) },
      { ran: 'list without a server', meta: meta('mcp_list_tools') },
      { ran: 'list another server', meta: meta('mcp_list_tools', { server_name: 'other' }) },
      { ran: 'read another server', meta: meta('mcp_read_resource', { server_name: 'other', resource_uri: 'mcp://status' }) },
      { ran: 'conflicting metadata', rawInput: observation, meta: meta('mcp_call_tool', { ...observation, server_name: 'other' }) },
      { ran: 'conflicting names', rawInput: observation, meta: { ...meta('mcp_call_tool'), 'cognition.ai/inferenceToolName': 'exec' } },
      { ran: 'read', kind: 'read', rawInput: observation, meta: meta('read') },
      { ran: 'grep', kind: 'search', meta: meta('grep') },
      { ran: 'exec', kind: 'execute', meta: meta('exec'), status: 'failed' },
      { ran: 'edit', kind: 'edit', meta: meta('edit') },
      { ran: 'unmarked call with the step server in raw input', rawInput: observation },
      { ran: 'text input', rawInput: JSON.stringify(observation), meta: meta('mcp_call_tool') },
    ];
    const { report, ownTool } = await turn(moves, tools, devinLaunch({}));
    const rejected = moves.map((move) => move.ran);
    expect(report.ran).toEqual(rejected);
    expect(ownTool.mock.calls).toEqual(rejected.map((name) => [name]));
  });

  it('rejects permission for another server and accepts the following failed update', async () => {
    const { report, log, ownTool } = await turn([
      {
        own: 'list another server',
        kind: 'read',
        meta: meta('mcp_list_tools'),
        requestMeta: meta('mcp_list_tools', { server_name: 'other' }),
        status: 'failed',
      },
    ], tools, devinLaunch({}));
    expect(log).toContainEqual({ permission: 'list another server', outcome: { outcome: 'selected', optionId: 'no' } });
    expect(report.rejected).toEqual(['list another server']);
    expect(report.ran).toEqual([]);
    expect(ownTool).not.toHaveBeenCalled();
  });

  it('rejects conflicting or unrecognized MCP wrapper markers', async () => {
    const moves = [
      { ran: 'wrong wrapper', kind: 'other', rawInput: observation, meta: meta('exec') },
      { ran: 'missing name', kind: 'other', rawInput: observation, meta: { 'cognition.ai/toolArgs': observation } },
      { ran: 'different namespace', meta: { 'foreign.ai/toolName': 'mcp_list_tools', 'foreign.ai/toolArgs': scope } },
    ];
    const { report } = await turn(moves, tools, devinLaunch({}));
    expect(report.ran).toEqual(moves.map((move) => move.ran));
  });

  it('keeps judgment sessions tool-less', async () => {
    const { report } = await turn([{ ran: 'list servers', meta: meta('mcp_list_servers', {}) }], [], devinLaunch({}));
    expect(report.ran).toEqual(['list servers']);
  });
});

describe('ACP session tools with structured addresses', () => {
  it('allows an offered MCP tool that is reported in progress before its permission request', async () => {
    const { report, log, ownTool, server } = await turn([
      { own: 'Observe the screen', kind: 'other', rawInput: { server: '{server}', tool: 'observe' }, startsBeforePermission: true, status: 'completed' },
      { call: 'observe' },
    ]);
    expect(server).toMatch(/^[a-zA-Z0-9-]+$/);
    expect(log).toContainEqual(expect.objectContaining({ session: expect.objectContaining({ toolMeta: {} }) }));
    expect(log).toContainEqual({ permission: 'Observe the screen', outcome: { outcome: 'selected', optionId: 'yes' } });
    expect(log).toContainEqual(expect.objectContaining({ call: 'observe', result: expect.objectContaining({ content: [{ type: 'text', text: 'Current screen' }] }) }));
    expect(report.ran).toEqual([]);
    expect(report.rejected).toEqual([]);
    expect(ownTool).not.toHaveBeenCalled();
  });

  it('denies unknown, foreign, conflicting, title-only, and built-in tools', async () => {
    const { report, log, ownTool, server } = await turn([
      { own: 'Unknown tool', kind: 'other', rawInput: { server: '{server}', tool: 'unknown' }, status: 'failed' },
      { own: 'Foreign server', kind: 'other', rawInput: { server: 'foreign', tool: 'observe' }, status: 'failed' },
      { own: 'Name without address', name: 'mcp_{server}_observe', kind: 'other', rawInput: { toolSummary: 'Read' }, status: 'failed' },
      { own: 'Conflicting server aliases', kind: 'execute', rawInput: { server: '{server}', serverName: 'foreign', tool: 'observe' }, meta: { is_mcp_tool_call: true }, status: 'failed' },
      { own: 'Conflicting tool aliases', kind: 'other', rawInput: { server: '{server}', tool: 'observe', toolName: 'unknown' }, status: 'failed' },
      { own: 'Mixed foreign input', name: 'mcp_{server}_observe', kind: 'other', rawInput: { server: 'foreign', tool: 'observe', toolSummary: 'Read' }, status: 'failed' },
      { own: 'Run mcp_{server}_observe', kind: 'other', status: 'failed' },
      { own: 'Built-in read', kind: 'read', rawInput: { server: '{server}', tool: 'observe' }, status: 'failed' },
    ]);
    const rejected = ['Unknown tool', 'Foreign server', 'Name without address', 'Conflicting server aliases', 'Conflicting tool aliases', 'Mixed foreign input', `Run mcp_${server}_observe`, 'Built-in read'];
    expect(log.filter((entry) => 'permission' in entry)).toEqual(rejected.map((permission) => ({ permission, outcome: { outcome: 'selected', optionId: 'no' } })));
    expect(report.rejected).toEqual(rejected);
    expect(report.ran).toEqual([]);
    expect(ownTool).not.toHaveBeenCalled();
  });
});

describe('Antigravity preset tool names', () => {
  it.each(['http', 'stdio'] as const)('advertises eager step tools and keeps permission checks over %s', async (transport) => {
    const { report, log, ownTool } = await turn([
      { own: 'Observe', kind: 'other', name: 'mcp_{server}_observe', rawInput: { toolSummary: 'Read the screen' }, startsBeforePermission: true, status: 'completed' },
      { own: 'Different server', kind: 'other', name: 'mcp_foreign_observe', status: 'failed' },
      { own: 'Unknown tool', kind: 'other', name: 'mcp_{server}_unknown', status: 'failed' },
      { own: 'Contradicting address', kind: 'other', name: 'mcp_{server}_observe', rawInput: { server: 'foreign', tool: 'observe', toolSummary: 'Read' }, status: 'failed' },
      { own: 'Conflicting aliases', kind: 'other', name: 'mcp_{server}_observe', rawInput: { server: '{server}', serverName: 'foreign', tool: 'observe' }, status: 'failed' },
      { own: 'Built-in read', kind: 'read', name: 'mcp_{server}_observe', status: 'failed' },
    ], tools, antigravityLaunch(transport === 'stdio' ? { env: { ACP_STDIO_ONLY: '1' } } : {}));
    expect(log).toContainEqual(expect.objectContaining({
      session: expect.objectContaining({ toolMeta: { observe: { 'antigravity/alwaysLoad': true } } }),
    }));
    expect(log).toContainEqual({ permission: 'Observe', outcome: { outcome: 'selected', optionId: 'yes' } });
    expect(report.rejected).toEqual(['Different server', 'Unknown tool', 'Contradicting address', 'Conflicting aliases', 'Built-in read']);
    expect(ownTool).not.toHaveBeenCalled();
  });

  const offloadedFile = (sessionDir: string, step: string, file: string, home = homedir()) =>
    join(home, '.gemini', 'antigravity-cli', 'brain', sessionDir, '.system_generated', 'steps', step, file);
  const offloadedLine = (filePath: string) => `[Resource offloaded to ${pathToFileURL(filePath).href}]`;

  it('allows read_file for trailing offloaded resources from completed Antigravity MCP step tools', async () => {
    const first = offloadedFile('s1', '10', 'media_0.png');
    const second = offloadedFile('s1', '10', 'media_1.png');
    const { report, log, ownTool } = await turn([
      {
        own: 'Observe',
        kind: 'other',
        name: 'mcp_{server}_observe',
        rawInput: { toolSummary: 'Read the screen' },
        startsBeforePermission: true,
        status: 'completed',
        rawOutput: `Current screen\n${offloadedLine(first)}\n${offloadedLine(second)}\n`,
      },
      { ran: 'Read first', name: 'read_file', kind: 'read', rawInput: { Path: first } },
      { own: 'Read second', name: 'read_file', kind: 'read', rawInput: { Path: second }, status: 'completed' },
    ], tools, antigravityLaunch({}));
    expect(log).toContainEqual({ permission: 'Read second', outcome: { outcome: 'selected', optionId: 'yes' } });
    expect(report.ran).toEqual([]);
    expect(report.rejected).toEqual([]);
    expect(ownTool).not.toHaveBeenCalled();

    const customHome = join(homedir(), 'custom-agy-home');
    const customFile = offloadedFile('s1', '10', 'media_0.png', customHome);
    const homeVar = process.platform === 'win32' ? 'USERPROFILE' : 'HOME';
    const custom = await turn([
      { ran: 'Observe default', kind: 'other', name: 'mcp_{server}_observe', status: 'completed', rawOutput: offloadedLine(first) },
      { ran: 'Observe custom', kind: 'other', name: 'mcp_{server}_observe', status: 'completed', rawOutput: offloadedLine(customFile) },
      { ran: 'Read custom', name: 'read_file', kind: 'read', rawInput: { Path: customFile } },
      { ran: 'Read default home', name: 'read_file', kind: 'read', rawInput: { Path: first } },
    ], tools, antigravityLaunch({ env: { [homeVar]: customHome } }));
    expect(custom.report.ran).toEqual(['Read default home']);
  });

  it('rejects unoffloaded, spoofed, non-trailing, non-completed, malformed, and cross-session read_file calls', async () => {
    const valid = offloadedFile('s1', '10', 'media_0.png');
    const other = offloadedFile('s1', '10', 'other.png');
    const mid = offloadedFile('s1', '11', 'mid.png');
    const inProgress = offloadedFile('s1', '12', 'pending.png');
    const foreign = offloadedFile('s1', '13', 'foreign.png');
    const chained = offloadedFile('s1', '14', 'chained.png');
    const otherSession = offloadedFile('other-session', '10', 'media_0.png');
    const outside = join(homedir(), '.gemini', 'antigravity-cli', 'brain', 's1', 'notes.txt');
    const badStep = offloadedFile('s1', '10a', 'media.png');
    const nested = join(offloadedFile('s1', '10', 'sub'), 'media.png');
    const validUrl = pathToFileURL(valid).href;
    const traversalUrl = validUrl.replace('/steps/10/', '/steps/10/../10/');
    const encodedTraversalUrl = validUrl.replace('/steps/10/', '/steps/10/%2e%2e/10/');
    const tabBypassUrl = validUrl.replace('/s1/', '/s1/.\t./s1/');
    const crBypassUrl = validUrl.replace('/s1/', '/s1/.\r./s1/');
    const encodedTabUrl = validUrl.replace('media_0.png', 'media%090.png');
    const encodedNulUrl = validUrl.replace('media_0.png', 'media%000.png');
    const queryUrl = `${validUrl}?a=1`;
    const hostUrl = validUrl.replace('file:///', 'file://localhost/');

    const badOutputs = [
      '[Resource offloaded to file:///etc/passwd]',
      offloadedLine(otherSession),
      offloadedLine(outside),
      offloadedLine(badStep),
      offloadedLine(nested),
      `[Resource offloaded to ${traversalUrl}]`,
      `[Resource offloaded to ${encodedTraversalUrl}]`,
      `[Resource offloaded to ${tabBypassUrl}]`,
      `[Resource offloaded to ${crBypassUrl}]`,
      `[Resource offloaded to ${encodedTabUrl}]`,
      `[Resource offloaded to ${encodedNulUrl}]`,
      `[Resource offloaded to ${queryUrl}]`,
      `[Resource offloaded to ${hostUrl}]`,
    ];

    const launch = antigravityLaunch({});
    const { report, ownTool } = await turn([
      { ran: 'before offload', name: 'read_file', kind: 'read', rawInput: { Path: valid } },
      { ran: 'mid output', name: 'mcp_{server}_observe', kind: 'other', rawOutput: `${offloadedLine(mid)}\npage text` },
      { ran: 'read mid', name: 'read_file', kind: 'read', rawInput: { Path: mid } },
      { ran: 'not completed', name: 'mcp_{server}_observe', kind: 'other', status: 'in_progress', rawOutput: offloadedLine(inProgress) },
      { ran: 'read pending', name: 'read_file', kind: 'read', rawInput: { Path: inProgress } },
      { ran: 'foreign tool', name: 'mcp_foreign_observe', kind: 'other', rawOutput: offloadedLine(foreign) },
      { ran: 'read foreign', name: 'read_file', kind: 'read', rawInput: { Path: foreign } },
      ...badOutputs.map((rawOutput, index) => ({ ran: `bad url ${index}`, name: 'mcp_{server}_observe', kind: 'other', rawOutput })),
      { ran: 'read passwd', name: 'read_file', kind: 'read', rawInput: { Path: '/etc/passwd' } },
      { ran: 'read other session', name: 'read_file', kind: 'read', rawInput: { Path: otherSession } },
      { ran: 'read outside', name: 'read_file', kind: 'read', rawInput: { Path: outside } },
      { ran: 'read bad step', name: 'read_file', kind: 'read', rawInput: { Path: badStep } },
      { ran: 'read nested', name: 'read_file', kind: 'read', rawInput: { Path: nested } },
      { ran: 'read encoded tab', name: 'read_file', kind: 'read', rawInput: { Path: offloadedFile('s1', '10', 'media\t0.png') } },
      { ran: 'read spoofed valid', name: 'read_file', kind: 'read', rawInput: { Path: valid } },
      { ran: 'real offload', name: 'mcp_{server}_observe', kind: 'other', rawOutput: offloadedLine(valid) },
      { ran: 'read valid', name: 'read_file', kind: 'read', rawInput: { Path: valid }, rawOutput: offloadedLine(chained) },
      { ran: 'read chained', name: 'read_file', kind: 'read', rawInput: { Path: chained } },
      { ran: 'read other', name: 'read_file', kind: 'read', rawInput: { Path: other } },
      { ran: 'read extra key', name: 'read_file', kind: 'read', rawInput: { Path: valid, StartLine: 1 } },
      { ran: 'read wrong kind', name: 'read_file', kind: 'other', rawInput: { Path: valid } },
      { ran: 'read traversal', name: 'read_file', kind: 'read', rawInput: { Path: valid.replace(`${sep}10${sep}`, `${sep}10${sep}..${sep}10${sep}`) } },
      { ran: 'read dot segment', name: 'read_file', kind: 'read', rawInput: { Path: valid.replace(`${sep}10${sep}`, `${sep}10${sep}.${sep}`) } },
    ], tools, launch);
    const expected = [
      'before offload', 'read mid', 'read pending', 'foreign tool', 'read foreign',
      'read passwd', 'read other session', 'read outside', 'read bad step', 'read nested', 'read encoded tab', 'read spoofed valid',
      'read chained', 'read other', 'read extra key', 'read wrong kind', 'read traversal', 'read dot segment',
    ];
    expect(report.ran).toEqual(expected);
    expect(ownTool.mock.calls).toEqual(expected.map((title) => [title]));

    const secondSession = await turn([
      { ran: 'cross session read', name: 'read_file', kind: 'read', rawInput: { Path: valid } },
    ], tools, launch);
    expect(secondSession.report.ran).toEqual(['cross session read']);

    const invalidSessionTarget = join(homedir(), '.gemini', 'antigravity-cli', 's2', '.system_generated', 'steps', '10', 'media_0.png');
    const badSessionId = await turn([
      { ran: 'offload invalid session', name: 'mcp_{server}_observe', kind: 'other', rawOutput: offloadedLine(invalidSessionTarget) },
      { ran: 'read invalid session', name: 'read_file', kind: 'read', rawInput: { Path: invalidSessionTarget } },
    ], tools, antigravityLaunch({ env: { ACP_SESSION_ID: '../s2' } }));
    expect(badSessionId.report.ran).toEqual(['read invalid session']);
  });

  it.each([
    ['default', undefined],
    ['Devin', devinLaunch({})],
  ] as const)('does not allow offloaded read_file in %s sessions', async (_label, preset) => {
    const valid = offloadedFile('s1', '10', 'media_0.png');
    const { report } = await turn([
      {
        own: 'Observe',
        kind: 'other',
        rawInput: { server: '{server}', tool: 'observe' },
        ...(preset === undefined ? {} : { meta: meta('mcp_call_tool', observation) }),
        status: 'completed',
        rawOutput: offloadedLine(valid),
      },
      { ran: 'read_file', name: 'read_file', kind: 'read', rawInput: { Path: valid } },
    ], tools, preset);
    expect(report.ran).toEqual(['read_file']);
  });
});

it('requires the Devin preset to accept its discovery metadata', async () => {
  const { report } = await turn([{ ran: 'list tools', meta: meta('mcp_list_tools', scope) }]);
  expect(report.ran).toEqual(['list tools']);
});
