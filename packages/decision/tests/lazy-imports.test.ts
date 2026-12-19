/**
 * Importing `@e2e-dev/decision` during `e2e.config.ts` load must stay light for
 * non-model commands (`e2e list`, `e2e cache`, `e2e doctor`) and cache-hit runs.
 * A resolve hook fails `ai`, `zod`, and `@swc/anyfiles-image` in a child Node
 * process so any eager runtime import breaks this test immediately.
 */

import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { expect, it } from 'vitest';

const execFileAsync = promisify(execFile);
const ENTRY_URL = new URL('../dist/index.js', import.meta.url).href;

/** Synchronous resolve hook (Node 22.15+) rejecting heavy runtime-only dependencies. */
const BLOCK_HEAVY_DEPS = [
  "import { registerHooks } from 'node:module';",
  "const blocked = ['ai', 'zod', '@swc/anyfiles-image'];",
  'registerHooks({',
  '  resolve(specifier, context, next) {',
  "    if (blocked.some((pkg) => specifier === pkg || specifier.startsWith(`${pkg}/`))) {",
  "      const error = new Error(`Eagerly imported ${specifier} from ${context.parentURL}`);",
  "      error.code = 'ERR_EAGER_IMPORT';",
  '      throw error;',
  '    }',
  '    return next(specifier, context);',
  '  },',
  '});',
].join('\n');

it('imports @e2e-dev/decision and constructs filter/executor without loading ai, zod, or @swc/anyfiles-image', async () => {
  const script = [
    `const { decisionExecutor, decisionFilter } = await import(${JSON.stringify(ENTRY_URL)});`,
    'const model = {',
    "  specificationVersion: 'v4',",
    "  provider: 'mock',",
    "  modelId: 'mock-1',",
    "  supportedQuestionTypes: ['choice', 'boolean'],",
    '  doDecide: async () => { throw new Error("unused"); },',
    '};',
    'const executor = decisionExecutor({ model });',
    'const filter = decisionFilter({ model });',
    'const blockedCodes = [];',
    "for (const pkg of ['ai', 'zod', '@swc/anyfiles-image']) {",
    '  try { await import(pkg); } catch (error) { blockedCodes.push(error.code); }',
    '}',
    'process.stdout.write(JSON.stringify({ executor: executor.name, filter: filter.name, blockedCodes }));',
  ].join('\n');

  const { stdout, stderr } = await execFileAsync(process.execPath, [
    '--import',
    `data:text/javascript,${encodeURIComponent(BLOCK_HEAVY_DEPS)}`,
    '--input-type=module',
    '-e',
    script,
  ]);
  expect(stderr).toBe('');
  expect(JSON.parse(stdout)).toEqual({
    executor: 'decision',
    filter: 'decision',
    blockedCodes: ['ERR_EAGER_IMPORT', 'ERR_EAGER_IMPORT', 'ERR_EAGER_IMPORT'],
  });
});
