/**
 * Tracks a trusted reference to Node.js's startup `Error.prepareStackTrace`
 * default so test collection can skip `new Error().stack` formatting via pure
 * identity comparison (`===`) without trusting function source text.
 */

import { realmSlot } from '@e2e-dev/core/lib/internal/realm-slot';

type PrepareStackTrace = NonNullable<typeof Error.prepareStackTrace>;

/** Shared across copies of `e2e` so entrypoints and `collect/registry.ts` agree. */
const trustedDefaultSlot = realmSlot<PrepareStackTrace>('e2e.trusted-default-stack-formatter.v1');

/** Preload flags that can execute user code and replace `Error.prepareStackTrace` before `e2e` starts. */
const PRELOAD_FLAGS: readonly string[] = ['-r', '--require', '--import', '--loader', '--experimental-loader'];

/**
 * Tokenizes `NODE_OPTIONS` following Node.js's whitespace and double-quote
 * (`"..."` with `\"` / `\\` escapes) rules. Returns `undefined` on an unclosed
 * quote or trailing escape so callers fail closed.
 */
function parseNodeOptions(raw: string): string[] | undefined {
  const tokens: string[] = [];
  let current = '';
  let inToken = false;
  let inQuotes = false;
  for (let i = 0; i < raw.length; i += 1) {
    const ch = raw[i];
    if (ch === undefined) break;
    if (inQuotes) {
      if (ch === '\\') {
        const next = raw[i + 1];
        if (next === undefined) return undefined;
        if (next === '"' || next === '\\') {
          current += next;
          i += 1;
        } else {
          current += ch;
        }
      } else if (ch === '"') {
        inQuotes = false;
      } else {
        current += ch;
      }
      continue;
    }
    if (ch === '"') {
      inQuotes = true;
      inToken = true;
    } else if (ch === ' ' || ch === '\t' || ch === '\n' || ch === '\r' || ch === '\f' || ch === '\v') {
      if (inToken) {
        tokens.push(current);
        current = '';
        inToken = false;
      }
    } else {
      current += ch;
      inToken = true;
    }
  }
  if (inQuotes) return undefined;
  if (inToken) tokens.push(current);
  return tokens;
}

/** Whether `arg` is a Node.js preload option (`-r`, `--require`, `--import`, `--loader`, `--experimental-loader`, or their `=` forms). */
function isPreloadOption(arg: string): boolean {
  for (const flag of PRELOAD_FLAGS) {
    if (arg === flag || arg.startsWith(`${flag}=`)) return true;
  }
  return false;
}

/**
 * Whether `execArgv` or `NODE_OPTIONS` contains a preload flag (or malformed
 * `NODE_OPTIONS` quoting) that could have installed a custom
 * `Error.prepareStackTrace` before `e2e` started.
 */
function hasPreloadFlags(execArgv: readonly string[], nodeOptions: string | undefined): boolean {
  for (const arg of execArgv) {
    if (arg === '--') break;
    if (isPreloadOption(arg)) return true;
  }
  if (nodeOptions !== undefined && nodeOptions.trim() !== '') {
    const tokens = parseNodeOptions(nodeOptions);
    if (tokens === undefined) return true;
    for (const token of tokens) {
      if (isPreloadOption(token)) return true;
    }
  }
  return false;
}

/**
 * Records the current `Error.prepareStackTrace` function as the trusted runtime
 * default when invoked at CLI/worker startup with no preload flags present.
 * Runs at most once per realm and fails closed when preload flags are active.
 */
export function captureTrustedDefaultStackFormatter(): void {
  if (trustedDefaultSlot.get(globalThis) !== undefined) return;
  if (hasPreloadFlags(process.execArgv, process.env['NODE_OPTIONS'])) return;
  const prepare = Error.prepareStackTrace;
  if (typeof prepare === 'function') {
    trustedDefaultSlot.set(globalThis, prepare);
  }
}

/**
 * Whether `Error.prepareStackTrace` is unset or identical (`===`) to the
 * trusted startup default captured by the CLI or worker entrypoint. Any custom
 * formatter — even one with identical source text — returns `false`.
 */
export function usesDefaultStackFormatter(): boolean {
  const prepare = Error.prepareStackTrace;
  if (prepare === undefined) return true;
  const trusted = trustedDefaultSlot.get(globalThis);
  return trusted !== undefined && prepare === trusted;
}
