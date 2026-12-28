import type { ToolCallUpdate } from '@agentclientprotocol/sdk/unstable';

const BUILT_IN_KINDS = new Set(['read', 'edit', 'delete', 'move', 'search', 'execute', 'fetch', 'think', 'switch_mode']);

export interface ToolPolicy {
  readonly allows: (call: Partial<ToolCallUpdate>, requestMeta: Record<string, unknown> | undefined) => boolean | undefined;
  readonly observe?: ((call: Partial<ToolCallUpdate>) => void) | undefined;
}

export function allowsStepTool(
  toolCall: Partial<ToolCallUpdate>,
  requestMeta: Record<string, unknown> | undefined,
  serverName: string,
  ours: ReadonlySet<string>,
): boolean {
  const meta = toolCall['_meta'];
  const claudeCode = meta?.['claudeCode'];
  if (claudeCode !== undefined) {
    return recordOf(claudeCode) && isNamedTool(claudeCode['toolName'], `mcp__${serverName}__`, ours);
  }
  const address = mcpAddressOf(toolCall.rawInput);
  const addressedEnvelope = address?.server === serverName && ours.has(address.tool)
    && recordOf(toolCall.rawInput) && Object.keys(toolCall.rawInput).every((key) => MCP_CALL_FIELDS.has(key));
  if (meta?.['is_mcp_tool_call'] === true || requestMeta?.['is_mcp_tool_approval'] === true) return addressedEnvelope;
  if (toolCall.kind != null && BUILT_IN_KINDS.has(toolCall.kind)) return false;
  return addressedEnvelope;
}

export function isNamedTool(name: unknown, prefix: string, ours: ReadonlySet<string>): boolean {
  return typeof name === 'string' && name.startsWith(prefix) && ours.has(name.slice(prefix.length));
}

export function recordOf(input: unknown): input is Record<string, unknown> {
  return typeof input === 'object' && input !== null && !Array.isArray(input);
}

export function mcpAddressOf(input: unknown): { server: string; tool: string } | null | undefined {
  if (!recordOf(input)) return undefined;
  const servers = [input['server'], input['serverName'], input['server_name']].filter((value) => value !== undefined);
  const tools = [input['tool'], input['toolName'], input['tool_name']].filter((value) => value !== undefined);
  if (servers.length === 0 && tools.length === 0) return undefined;
  const [server] = servers;
  const [tool] = tools;
  if (typeof server !== 'string' || typeof tool !== 'string'
      || !servers.every((value) => value === server) || !tools.every((value) => value === tool)) return null;
  return { server, tool };
}

const MCP_CALL_FIELDS = new Set(['server', 'serverName', 'server_name', 'tool', 'toolName', 'tool_name', 'arguments', 'args', 'input']);
