import { homedir } from 'node:os';
import { isAbsolute, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { ToolCallUpdate } from '@agentclientprotocol/sdk/unstable';
import type { AgentLaunch } from './session.ts';
import { isNamedTool, mcpAddressOf, recordOf, type ToolPolicy } from './tool-identity.ts';
import type { NativeAcpOptions } from './types.ts';

export function devinLaunch(options: NativeAcpOptions): AgentLaunch {
  return {
    command: 'devin',
    args: [...(options.args ?? []), 'acp', ...(options.model === undefined ? [] : ['--model', options.model])],
    env: options.env,
    effort: options.effort,
    signIn: 'run `devin auth login` or set WINDSURF_API_KEY',
    isSignInError: (error) => /^(?:Authentication required|Please log in)\b/i.test(error.message),
    toolPolicy: (server, tools) => ({ allows: (call, requestMeta) => devinToolIdentity(call, requestMeta, server, tools) }),
  };
}

export function antigravityLaunch(options: NativeAcpOptions): AgentLaunch {
  const home = homeDir(options.env);
  return {
    command: 'agy',
    args: [...(options.args ?? []), 'acp'],
    env: options.env,
    model: options.model,
    effort: options.effort,
    signIn: 'run `agy acp --login`',
    toolMeta: { 'antigravity/alwaysLoad': true },
    toolPolicy: (server, tools, sessionId) => antigravityToolPolicy(server, tools, sessionId, home),
  };
}

const OFFLOADED_LINE = /^\[Resource offloaded to (file:\/\/[^\]]+)\]$/;

function homeDir(overrides: Readonly<Record<string, string>> | undefined, platform = process.platform): string {
  if (overrides !== undefined) {
    const keys = platform === 'win32' ? ['USERPROFILE', 'HOME'] : ['HOME'];
    for (const target of keys) {
      const value = platform === 'win32'
        ? Object.entries(overrides).find(([name]) => name.toUpperCase() === target)?.[1]
        : overrides[target];
      if (value !== undefined && value !== '') return value;
    }
  }
  return homedir();
}

function antigravityToolPolicy(server: string, tools: ReadonlySet<string>, sessionId: string, home: string): ToolPolicy {
  const stepsRoot = isSegment(sessionId)
    ? resolve(home, '.gemini', 'antigravity-cli', 'brain', sessionId, '.system_generated', 'steps')
    : undefined;
  const offloaded = new Set<string>();
  return {
    allows(call) {
      if (call.name === 'read_file') return isAllowedOffloadedRead(call, offloaded);
      if (call.name == null || !call.name.startsWith('mcp_')) return undefined;
      return isAntigravityMcpTool(call, server, tools);
    },
    observe(call) {
      if (stepsRoot !== undefined && call.status === 'completed' && isAntigravityMcpTool(call, server, tools)) {
        recordOffloaded(call.rawOutput, stepsRoot, offloaded);
      }
    },
  };
}

function isAntigravityMcpTool(call: Partial<ToolCallUpdate>, server: string, tools: ReadonlySet<string>): boolean {
  if (typeof call.name !== 'string') return false;
  const prefix = `mcp_${server}_`;
  const address = mcpAddressOf(call.rawInput);
  return call.kind === 'other' && isNamedTool(call.name, prefix, tools)
    && (address === undefined || (address?.server === server && address.tool === call.name.slice(prefix.length)));
}

function isAllowedOffloadedRead(call: Partial<ToolCallUpdate>, offloaded: ReadonlySet<string>): boolean {
  if (call.kind !== 'read' || !recordOf(call.rawInput)) return false;
  const keys = Object.keys(call.rawInput);
  const inputPath = call.rawInput['Path'];
  if (keys.length !== 1 || keys[0] !== 'Path' || typeof inputPath !== 'string' || inputPath === '') return false;
  if (!isAbsolute(inputPath) || /[/\\]$/.test(inputPath) || hasControlChar(inputPath) || inputPath.split(/[/\\]/).some((segment) => segment === '.' || segment === '..')) return false;
  return offloaded.has(resolve(inputPath));
}

function recordOffloaded(rawOutput: unknown, stepsRoot: string, offloaded: Set<string>): void {
  if (typeof rawOutput !== 'string') return;
  const lines = rawOutput.trimEnd().split(/\r?\n/);
  for (let i = lines.length - 1; i >= 0; i -= 1) {
    const match = OFFLOADED_LINE.exec(lines[i]!);
    const parsed = match === null ? undefined : parseOffloadedUrl(match[1]!, stepsRoot);
    if (parsed === undefined) break;
    offloaded.add(parsed);
  }
}

function parseOffloadedUrl(urlText: string, stepsRoot: string): string | undefined {
  if (!urlText.startsWith('file:///') || hasControlChar(urlText) || /[?#\\]/.test(urlText)) return undefined;
  try {
    if (urlText.slice('file:///'.length).split('/').some((segment) => !isSegment(segment) || !isSegment(decodeURIComponent(segment)))) return undefined;
    const url = new URL(urlText);
    if (url.protocol !== 'file:' || url.host !== '' || url.username !== '' || url.password !== '') return undefined;
    const normalized = resolve(fileURLToPath(url));
    const rel = relative(stepsRoot, normalized);
    const parts = isAbsolute(rel) ? [] : rel.split(sep);
    return parts.length === 2 && /^\d+$/.test(parts[0] ?? '') && isSegment(parts[1]) ? normalized : undefined;
  } catch {
    return undefined;
  }
}

function isSegment(segment: string | undefined): boolean {
  if (segment === undefined || segment === '' || segment === '.' || segment === '..') return false;
  return !hasControlChar(segment) && !/[/\\]/.test(segment);
}

function hasControlChar(text: string): boolean {
  for (let i = 0; i < text.length; i += 1) {
    const code = text.charCodeAt(i);
    if (code <= 0x1f || code === 0x7f) return true;
  }
  return false;
}

const COGNITION_TOOL_NAME = 'cognition.ai/toolName';
const COGNITION_INFERENCE_TOOL_NAME = 'cognition.ai/inferenceToolName';
const COGNITION_TOOL_ARGS = 'cognition.ai/toolArgs';

function devinToolIdentity(call: Partial<ToolCallUpdate>, requestMeta: Record<string, unknown> | undefined, serverName: string, ours: ReadonlySet<string>): boolean | undefined {
  const meta = call['_meta'];
  const names = [meta?.[COGNITION_TOOL_NAME], meta?.[COGNITION_INFERENCE_TOOL_NAME], requestMeta?.[COGNITION_TOOL_NAME], requestMeta?.[COGNITION_INFERENCE_TOOL_NAME]]
    .filter((name) => name !== undefined);
  const explicitArgs = [meta?.[COGNITION_TOOL_ARGS], requestMeta?.[COGNITION_TOOL_ARGS]].filter((input) => input != null);
  if (names.length === 0 && explicitArgs.length === 0) return undefined;
  const name = names[0];
  if (ours.size === 0 || names.some((reported) => reported !== name)) return false;
  if (isNamedTool(name, `mcp__${serverName}__`, ours)) return true;
  const inputs = [call.rawInput, ...explicitArgs].filter((input) => input != null);
  if (name === 'mcp_list_servers') return inputs.every((input) => recordOf(input) && Object.keys(input).length === 0);
  return inputs.length > 0 && inputs.every((input) => wrapperInputAllowed(name, input, serverName, ours));
}

function wrapperInputAllowed(name: unknown, input: unknown, serverName: string, ours: ReadonlySet<string>): boolean {
  if (!recordOf(input) || input['server_name'] !== serverName) return false;
  const keys = Object.keys(input);
  switch (name) {
    case 'mcp_list_tools':
      return keys.length === 1;
    case 'mcp_read_resource':
      return keys.length === 2 && typeof input['resource_uri'] === 'string';
    case 'mcp_call_tool':
      return typeof input['tool_name'] === 'string'
        && ours.has(input['tool_name'])
        && keys.every((key) => key === 'server_name' || key === 'tool_name' || key === 'arguments');
    default:
      return false;
  }
}

