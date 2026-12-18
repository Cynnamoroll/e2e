/**
 * A test's reported source is where the test file declared it. The runner
 * reads it off a stack whose frames for its own code, once source-mapped,
 * point at `src/` while the running module lives in `dist/`; those frames must
 * never win, and neither may a project helper that wraps `test()`. The built
 * CLI is spawned because a vitest fork reports raw transformed positions,
 * while a plain Node process maps them as users see.
 */

import { execFile } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { promisify } from 'node:util';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import type { Report } from '../../src/index.ts';
import { createProject } from '../helpers/run-project.ts';

const execFileAsync = promisify(execFile);
const CLI = fileURLToPath(new URL('../../dist/cli/bin.js', import.meta.url));
const PACKAGE_ROOT = fileURLToPath(new URL('../../', import.meta.url));

/** Builds a base64 inline Source Map v3 comment for synthetic compiled `.js` fixtures. */
function inlineMap(sources: readonly string[], mappings: string, sourceRoot?: string): string {
  const payload = {
    version: 3,
    sources,
    names: [],
    mappings,
    ...(sourceRoot === undefined ? {} : { sourceRoot }),
  };
  return `//# sourceMappingURL=data:application/json;base64,${Buffer.from(JSON.stringify(payload)).toString('base64')}`;
}

/** Baseline CLI environment with `CI` and inherited `NODE_OPTIONS` cleared so no-preload runs stay deterministic. */
function cleanEnv(nodeOptions?: string): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = { ...process.env, CI: '' };
  delete env['NODE_OPTIONS'];
  if (nodeOptions !== undefined) env['NODE_OPTIONS'] = nodeOptions;
  return env;
}

const CONFIG = `import { defineEngine } from 'e2e/engine';

export default {
  targets: [
    {
      name: 'fake',
      engine: defineEngine({
        name: 'fake',
        version: '1',
        platform: 'custom',
        start: async () => ({ launch: async () => ({ observe: async () => snapshot([]), dispose: async () => undefined }), dispose: async () => undefined }),
      }),
    },
  ],
  cache: 'off',
};
`;

const DIRECT = `import { test } from 'e2e';

test('declares its source', async () => {});
`;

/** A project helper every test goes through, as suites with shared setup have. */
const HELPER = `import { test } from 'e2e';

export function dashboardTest(title: string, body: () => Promise<void>) {
  return test(title, async () => {
    await body();
  });
}
`;

const WRAPPED = `import { dashboardTest } from '../support/test.ts';

dashboardTest('declares its source through a helper', async () => {});
`;

const SHARED = `import { test } from 'e2e';

test('declares its source in an imported module', async () => {});
`;

const IMPORTS_SHARED = `import './shared/declarations.ts';
`;

describe('test source location', () => {
  const project = createProject({
    'e2e.config.ts': CONFIG,
    'support/test.ts': HELPER,
    'tests/direct.e2e.ts': DIRECT,
    'tests/wrapped.e2e.ts': WRAPPED,
    'tests/imports-shared.e2e.ts': IMPORTS_SHARED,
    'tests/shared/declarations.ts': SHARED,
  });
  let report: Report;
  let runOutput = '';

  beforeAll(async () => {
    const outcome = await execFileAsync(process.execPath, [CLI, 'run'], {
      cwd: project.dir,
      env: cleanEnv(),
    }).catch((error: { stdout?: string; stderr?: string }) => error);
    runOutput = `${outcome.stdout ?? ''}${outcome.stderr ?? ''}`;
    report = JSON.parse(
      readFileSync(path.join(project.dir, '.e2e', 'report.json'), 'utf8'),
    ) as Report;
  });

  afterAll(() => {
    project.cleanup();
  });

  const sourceOf = (title: string) => {
    const result = report.run.results.find((candidate) => candidate.titlePath.at(-1) === title);
    expect(result, title).toBeDefined();
    return result!.source;
  };

  it('runs the project once with source maps as users see them', () => {
    expect(report.run.status, runOutput).toBe('passed');
    expect(report.run.results).toHaveLength(3);
  });

  it('points at the test() call in the test file, not at the runner', () => {
    expect(sourceOf('declares its source')).toEqual({
      file: 'tests/direct.e2e.ts',
      line: 3,
      column: 1,
    });
  });

  it('points at the helper call in the test file, not inside the helper', () => {
    expect(sourceOf('declares its source through a helper')).toEqual({
      file: 'tests/wrapped.e2e.ts',
      line: 3,
      column: 1,
    });
  });

  it('points into an imported module that declares the test itself', () => {
    expect(sourceOf('declares its source in an imported module')).toEqual({
      file: 'tests/shared/declarations.ts',
      line: 3,
      column: 1,
    });
  });

  it('selects the test a file:line positional names by that mapped line, in any positional form', async () => {
    const env = cleanEnv();
    const listed = await execFileAsync(
      process.execPath,
      [CLI, 'list', '--reporter', 'json', 'tests/direct.e2e.ts:3', 'wrapped:3'],
      { cwd: project.dir, env },
    );
    const { pairs } = JSON.parse(listed.stdout) as { pairs: { title: string }[] };
    expect(pairs.map((pair) => pair.title)).toEqual(['declares its source', 'declares its source through a helper']);

    const missed = await execFileAsync(process.execPath, [CLI, 'list', 'tests/direct.e2e.ts:2'], { cwd: project.dir, env }).then(
      (): never => {
        throw new Error('expected the list to fail');
      },
      (error: { code?: number; stderr?: string }) => error,
    );
    expect(missed.code).toBe(2);
    expect(missed.stderr).toContain(
      'NO_TESTS: 3 tests were collected but none is runnable: 1 not declared at a line a positional named: tests/direct.e2e.ts:2 names no test (declared at line 3), 2 file not selected by a positional argument; pass --pass-with-no-tests to allow this',
    );

    // A test the file registers from an imported module is declared there; line 3 of the importer names nothing.
    const imported = await execFileAsync(process.execPath, [CLI, 'list', 'tests/imports-shared.e2e.ts:3'], { cwd: project.dir, env }).then(
      (): never => {
        throw new Error('expected the list to fail');
      },
      (error: { code?: number; stderr?: string }) => error,
    );
    expect(imported.code).toBe(2);
    expect(imported.stderr).toContain('tests/imports-shared.e2e.ts:3 names no test (the file declares no test itself)');
  });
});

/** A helper that declares a whole group, so the test file's frame is the outermost of a deep stack. */
const GROUP_HELPER = `import { test } from 'e2e';

export function crud(names: string[]) {
  test.describe('crud', () => {
    test('lists', async () => {});
    test.each(names)('creates %s', async () => {});
    test.for(names)('deletes %s', async () => {});
  });
}
`;

const GROUPED = `import { crud } from '../support/crud.ts';

crud(['a task', 'a project']);
`;

describe('test source location of test.each and test.for rows', () => {
  const project = createProject({
    'e2e.config.ts': CONFIG,
    'support/crud.ts': GROUP_HELPER,
    'tests/grouped.e2e.ts': GROUPED,
  });

  afterAll(() => {
    project.cleanup();
  });

  it('points every row at the helper call in the test file, as it does a plain test beside them', async () => {
    const outcome = await execFileAsync(process.execPath, [CLI, 'run'], {
      cwd: project.dir,
      env: cleanEnv(),
    }).catch((error: { stdout?: string; stderr?: string }) => error);
    const report = JSON.parse(readFileSync(path.join(project.dir, '.e2e', 'report.json'), 'utf8')) as Report;
    expect(report.run.status, `${outcome.stdout ?? ''}${outcome.stderr ?? ''}`).toBe('passed');
    expect(report.run.results.map((result) => [result.titlePath.at(-1), result.source])).toEqual(
      ['lists', 'creates a task', 'creates a project', 'deletes a task', 'deletes a project'].map((title) => [
        title,
        { file: 'tests/grouped.e2e.ts', line: 3, column: 1 },
      ]),
    );
  });
});

/**
 * A row table that wraps onto more lines. V8 places a curried call such as
 * `test.each(rows)(title, fn)` at its second call, the `])(` line, so the row
 * must take the line its first call opens on, and so must a table kept and
 * called later in the same scope. A `skipIf` or `runIf` registrar keeps the
 * line of each call, wrapped condition or not.
 */
const WRAPPING = `import { test } from 'e2e';
import { onlyHere } from '../support/only.ts';

test.each([
  ['a'],
  ['b'],
])('row %s', async () => {});

test.skipIf(
  false,
)('wrapped condition', async () => {});

test.for([
  ['c'],
])
('own line %s', async () => {});

const kept = test.runIf(true);
kept('kept first', async () => {});
kept('kept second', async () => {});
const get = () => kept;
get()('through a getter', async () => {});
(0, kept)('through a comma', async () => {});

onlyHere('from a support module', async () => {});

const rows = () => test.for([['d']]);
rows()('from a factory %s', async () => {});

test.each([
  [/a\\)/.source],
])('regex %s', async () => {});

test.each([
  ['e'],
])?.('optional %s', async () => {});

const wrap = (registrar: typeof kept) => registrar;
wrap(
  test.runIf(true),
)('through a helper', async () => {});
wrap(
  test.runIf(true),
).bind(null)('through a helper and bind', async () => {});
const table = test.each([
  ['g'],
]);
table('kept table %s', async () => {});
`;

/** The same wrapped table with a carriage return alone ending each line, which ECMAScript counts as a line break. */
const CARRIAGE_RETURNS = "import { test } from 'e2e';\r\rtest.each([\r  ['f'],\r])('cr %s', async () => {});\r";

const ONLY = `import { test } from 'e2e';

export const onlyHere = test.runIf(true);
`;

describe('test source location of a call that wraps onto more lines', () => {
  const project = createProject({
    'e2e.config.ts': CONFIG,
    'support/only.ts': ONLY,
    'tests/wrapping.e2e.ts': WRAPPING,
    'tests/carriage-returns.e2e.ts': CARRIAGE_RETURNS,
  });
  const env = cleanEnv();

  afterAll(() => {
    project.cleanup();
  });

  it('points a wrapped test.each at the line its call opens on, and a skipIf or runIf registrar at each call', async () => {
    const outcome = await execFileAsync(process.execPath, [CLI, 'run'], { cwd: project.dir, env }).catch(
      (error: { stdout?: string; stderr?: string }) => error,
    );
    const report = JSON.parse(readFileSync(path.join(project.dir, '.e2e', 'report.json'), 'utf8')) as Report;
    expect(report.run.status, `${outcome.stdout ?? ''}${outcome.stderr ?? ''}`).toBe('passed');
    const wrapping = report.run.results.filter((result) => result.source?.file === 'tests/wrapping.e2e.ts');
    const carriageReturns = report.run.results.filter((result) => result.source?.file === 'tests/carriage-returns.e2e.ts');
    expect(carriageReturns.map((result) => [result.titlePath.at(-1), `${result.source?.file}:${result.source?.line}`])).toEqual([
      ['cr f', 'tests/carriage-returns.e2e.ts:3'],
    ]);
    expect(wrapping.map((result) => [result.titlePath.at(-1), `${result.source?.file}:${result.source?.line}`])).toEqual([
      ['row a', 'tests/wrapping.e2e.ts:4'],
      ['row b', 'tests/wrapping.e2e.ts:4'],
      ['wrapped condition', 'tests/wrapping.e2e.ts:11'],
      ['own line c', 'tests/wrapping.e2e.ts:13'],
      ['kept first', 'tests/wrapping.e2e.ts:19'],
      ['kept second', 'tests/wrapping.e2e.ts:20'],
      ['through a getter', 'tests/wrapping.e2e.ts:22'],
      ['through a comma', 'tests/wrapping.e2e.ts:23'],
      ['from a support module', 'tests/wrapping.e2e.ts:25'],
      ['from a factory d', 'tests/wrapping.e2e.ts:28'],
      ['regex a\\)', 'tests/wrapping.e2e.ts:30'],
      ['optional e', 'tests/wrapping.e2e.ts:34'],
      ['through a helper', 'tests/wrapping.e2e.ts:41'],
      ['through a helper and bind', 'tests/wrapping.e2e.ts:44'],
      ['kept table g', 'tests/wrapping.e2e.ts:45'],
    ]);
  });

  it('selects every row of a wrapped table by the line its call opens on', async () => {
    const listed = await execFileAsync(process.execPath, [CLI, 'list', '--reporter', 'json', 'tests/wrapping.e2e.ts:4'], {
      cwd: project.dir,
      env,
    });
    const { pairs } = JSON.parse(listed.stdout) as { pairs: { title: string }[] };
    expect(pairs.map((pair) => pair.title)).toEqual(['row a', 'row b']);
  });
});

const PARITY_CONFIG = `import { defineEngine } from 'e2e/engine';

export default {
  tests: ['tests/**/*.e2e.ts', 'tests/**/*.e2e.js', 'tests/**/*.e2e.cts'],
  targets: [
    {
      name: 'fake',
      engine: defineEngine({
        name: 'fake',
        version: '1',
        platform: 'custom',
        start: async () => ({ launch: async () => ({ observe: async () => snapshot([]), dispose: async () => undefined }), dispose: async () => undefined }),
      }),
    },
  ],
  cache: 'off',
};
`;

const DIRECT_JS = `import { test } from 'e2e';

test('declares its source in js', async () => {});
`;

const DIRECT_CTS = `import e2e = require('e2e');

const { test } = e2e;
test('declares its source in cts', async () => {});
`;

const DEEP_HELPER = `import { test } from 'e2e';

export function deepTest(depth: number, title: string, body: () => Promise<void>): void {
  if (depth > 0) {
    deepTest(depth - 1, title, body);
    return;
  }
  test(title, body);
}
`;

const DEEP_TEST = `import { deepTest } from '../support/deep.ts';

deepTest(250, 'declares its source past 200 frames', async () => {});
`;

const ASYNC_HELPER = `import { test } from 'e2e';

export async function asyncTest(title: string, body: () => Promise<void>): Promise<void> {
  await Promise.resolve();
  test(title, body);
}
`;

const ASYNC_TEST = `import { asyncTest } from '../support/async-helper.ts';

await asyncTest('declares its source through an async helper', async () => {});
`;

const DYNAMIC_REGISTRAR = `import { test } from 'e2e';

test('declares its source via dynamic import', async () => {});
test.each(['x', 'y'])('dynamic each %s', async () => {});
`;

const DYNAMIC_IMPORT_A = `// Dynamic import of a registrar must match V8 Error.stack parity and track the registrar.

await import('./shared/dynamic-registrar.ts');
`;

const DYNAMIC_IMPORT_B = `// A second file dynamically importing the same registrar must also receive its tests.

await import('./shared/dynamic-registrar.ts');
`;

const CJS_REGISTRAR = `const { test } = require('e2e');

test('declares its source via async cjs require', async () => {});
`;

const ASYNC_CJS_HELPER = `import { createRequire } from 'node:module';

export async function loadCjsRegistrar(): Promise<void> {
  await Promise.resolve();
  createRequire(import.meta.url)('../tests/shared/cjs-registrar.cjs');
}
`;

const ASYNC_CJS_TEST = `import { loadCjsRegistrar } from '../support/async-cjs.ts';

await loadCjsRegistrar();
`;

const SHARED_REGISTRAR = `import { test } from 'e2e';

test('from shared registrar', async () => {});
`;

const SHARED_IMPORTER_A = `import './shared/shared-registrar.ts';
`;

const SHARED_IMPORTER_B = `import './shared/shared-registrar.ts';
`;

const MULTI_HELPER_A = `import { viaB } from './multi-b.ts';

export function viaA(title: string): void {
  viaB(title);
}
`;

const MULTI_HELPER_B = `import { test } from 'e2e';

export function viaB(title: string): void {
  test(title, async () => {});
}
`;

const MULTI_HELPER_TEST = `import { viaA } from '../support/multi-a.ts';

viaA('multi helper one');
viaA('multi helper two');
`;

const WRAPPED_EACH_HELPER = `import { test } from 'e2e';

export function wrappedEachHelper(items: readonly string[]): void {
  test.each([
    [items[0]],
    [items[1]],
  ])('helper wrapped each %s', async () => {});

  test.for([
    items[0],
    items[1],
  ])('helper wrapped for %s', async () => {});
}
`;

const WRAPPED_HELPER_TEST = `import { wrappedEachHelper } from '../support/wrapped-each-helper.ts';

wrappedEachHelper(['alpha', 'beta']);
`;

/** Compiled `.js` with a same-file relative source map + `sourceRoot` mapping line 3 to line 11, col 1. */
const SAME_FILE_MAP_JS = `import { test } from 'e2e';

test('same-file relative source map', async () => {});
${inlineMap(['same-file-map.e2e.js'], ';;AAUA', '../tests/')}
`;

/** Compiled `.js` with `;;AAUA` (3:1 -> 11:1) where `test()` sits on line 4 col 1 and `test.each()` on line 5. */
const SAME_FILE_MAP_AFTER_LINE_JS = `import { test } from 'e2e';


test('same-file map past mapped line', async () => {});
test.each(['p'])('same-file map each past mapped line %s', async () => {});
${inlineMap(['same-file-map-after-line.e2e.js'], ';;AAUA', '../tests/')}
`;

/** Compiled `.js` with `;;AAUA` (3:1 -> 11:1) where `test()` sits at line 3 col 5 (indented). */
const SAME_FILE_MAP_INDENTED_JS = `import { test } from 'e2e';

    test('same-file map indented column', async () => {});
${inlineMap(['same-file-map-indented.e2e.js'], ';;AAUA', '../tests/')}
`;

/** CJS helper initially carrying no source map, then rewritten with an inline map and re-required in one collection. */
const RELOADABLE_CJS = `const { test } = require('e2e');

test('from cjs helper before reload', async () => {});
`;

const RELOAD_CJS_TEST = `import { readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const helperPath = require.resolve('../support/reloadable.cjs');
const original = readFileSync(helperPath, 'utf8');
require(helperPath);
try {
  const map = ${JSON.stringify(inlineMap(['../tests/reload-cjs.e2e.ts'], ';;AAUA'))};
  writeFileSync(helperPath, \`const { test } = require('e2e');\\n\\ntest('from cjs helper after reload', async () => {});\\n\${map}\\n\`, 'utf8');
  delete require.cache[helperPath];
  require(helperPath);
} finally {
  writeFileSync(helperPath, original, 'utf8');
}
`;

/** Compiled `.js` helper whose inline source map relocates its frame into `moduleFile` line 11, col 1. */
const SM_INTO_MODULE_HELPER = `import { test } from 'e2e';
export function runMapped(title) {
  test(title, async () => {});
}
${inlineMap(['../tests/sm-into-module.e2e.ts'], ';;AAUA')}
`;

const SM_INTO_MODULE_TEST = `import { runMapped } from '../support/sm-into-module.js';

runMapped('relocated into moduleFile');
`;

/** Compiled `.js` helper whose inline source map relocates its frame into `RUNNER_ROOTS`. */
const SM_INTO_RUNNER_HELPER = `import { test } from 'e2e';
export function callInsideMappedToRunner(title) {
  test(title, async () => {});
}
${inlineMap([pathToFileURL(path.join(PACKAGE_ROOT, 'src', 'virtual-runner.ts')).href], ';;AAUA')}
`;

const SM_RUNNER_OUTER = `import { callInsideMappedToRunner } from '../../support/sm-into-runner.js';

callInsideMappedToRunner('relocated into runner');
`;

const SM_RUNNER_ENTRY = `import './shared/sm-runner-outer.ts';
`;

/** Compiled `.js` helper whose inline source map relocates its frame into `node_modules`. */
const SM_INTO_NM_HELPER = `import { test } from 'e2e';
export function callInsideMappedToNodeModules(title) {
  test(title, async () => {});
}
${inlineMap(['../node_modules/fake-pkg/index.ts'], ';;AAUA')}
`;

const SM_NM_OUTER = `import { callInsideMappedToNodeModules } from '../../support/sm-into-nm.js';

callInsideMappedToNodeModules('relocated into node_modules');
`;

const SM_NM_ENTRY = `import './shared/sm-nm-outer.ts';
`;

/** Compiled `.js` helper whose inline source map uses a non-`file:` URL source. */
const SM_NONFILE_HELPER = `import { test } from 'e2e';
export function callNonFileMapped(title) {
  test(title, async () => {});
}
${inlineMap(['https://example.test/virtual.ts'], ';;AAUA')}
`;

const SM_NONFILE_OUTER = `import { callNonFileMapped } from '../../support/sm-nonfile.js';

callNonFileMapped('non-file source map');
`;

const SM_NONFILE_ENTRY = `import './shared/sm-nonfile-outer.ts';
`;

const EVAL_SOURCE_URL_TEST = `import { fileURLToPath } from 'node:url';
import { test } from 'e2e';

const selfFile = fileURLToPath(import.meta.url);
globalThis.__e2eEvalTest = test;
eval(\`
globalThis.__e2eEvalTest('named eval targeting self', async () => {});
//# sourceURL=\${selfFile}
\`);
`;

/** Tables opened before top-level `await` and invoked after, plus helper-scope guards. */
const AWAIT_EACH_TEST = `import { test } from 'e2e';
const each = test.each([1]);
const rows = test.for([1]);
const makeEach = () => test.each([2]);
const fromHelper = makeEach();
const makeFor = () => test.for([3]);
const forFromHelper = makeFor();
const topHeld = test.each([4]);
function invokeInHelper(reg: typeof topHeld) {
  reg('invoked in helper %s', async () => {});
}
await Promise.resolve();
each('awaited each %s', async () => {});
rows('awaited for %s', async () => {});
fromHelper('awaited helper each %s', async () => {});
forFromHelper('awaited helper for %s', async () => {});
invokeInHelper(topHeld);
`;

describe('test source location fast-path parity', () => {
  const project = createProject({
    'e2e.config.ts': PARITY_CONFIG,
    'support/deep.ts': DEEP_HELPER,
    'support/async-helper.ts': ASYNC_HELPER,
    'support/async-cjs.ts': ASYNC_CJS_HELPER,
    'support/multi-a.ts': MULTI_HELPER_A,
    'support/multi-b.ts': MULTI_HELPER_B,
    'support/wrapped-each-helper.ts': WRAPPED_EACH_HELPER,
    'support/sm-into-module.js': SM_INTO_MODULE_HELPER,
    'support/sm-into-runner.js': SM_INTO_RUNNER_HELPER,
    'support/sm-into-nm.js': SM_INTO_NM_HELPER,
    'support/sm-nonfile.js': SM_NONFILE_HELPER,
    'support/reloadable.cjs': RELOADABLE_CJS,
    'tests/shared/dynamic-registrar.ts': DYNAMIC_REGISTRAR,
    'tests/shared/cjs-registrar.cjs': CJS_REGISTRAR,
    'tests/shared/shared-registrar.ts': SHARED_REGISTRAR,
    'tests/shared/sm-runner-outer.ts': SM_RUNNER_OUTER,
    'tests/shared/sm-nm-outer.ts': SM_NM_OUTER,
    'tests/shared/sm-nonfile-outer.ts': SM_NONFILE_OUTER,
    'tests/direct-js.e2e.js': DIRECT_JS,
    'tests/direct-cjs.e2e.cts': DIRECT_CTS,
    'tests/deep.e2e.ts': DEEP_TEST,
    'tests/async-helper.e2e.ts': ASYNC_TEST,
    'tests/async-cjs.e2e.ts': ASYNC_CJS_TEST,
    'tests/await-each.e2e.ts': AWAIT_EACH_TEST,
    'tests/eval-source-url.e2e.js': EVAL_SOURCE_URL_TEST,
    'tests/dynamic-import-a.e2e.ts': DYNAMIC_IMPORT_A,
    'tests/dynamic-import-b.e2e.ts': DYNAMIC_IMPORT_B,
    'tests/registrar-a.e2e.ts': SHARED_IMPORTER_A,
    'tests/registrar-b.e2e.ts': SHARED_IMPORTER_B,
    'tests/multi-helper.e2e.ts': MULTI_HELPER_TEST,
    'tests/wrapped-helper.e2e.ts': WRAPPED_HELPER_TEST,
    'tests/reload-cjs.e2e.ts': RELOAD_CJS_TEST,
    'tests/same-file-map.e2e.js': SAME_FILE_MAP_JS,
    'tests/same-file-map-after-line.e2e.js': SAME_FILE_MAP_AFTER_LINE_JS,
    'tests/same-file-map-indented.e2e.js': SAME_FILE_MAP_INDENTED_JS,
    'tests/sm-into-module.e2e.ts': SM_INTO_MODULE_TEST,
    'tests/sm-runner-entry.e2e.ts': SM_RUNNER_ENTRY,
    'tests/sm-nm-entry.e2e.ts': SM_NM_ENTRY,
    'tests/sm-nonfile-entry.e2e.ts': SM_NONFILE_ENTRY,
  });
  const virtualGeneratorPath = path.join(project.dir, 'tests', 'virtual', 'from-generator.js');
  writeFileSync(
    path.join(project.dir, 'tests', 'static-source-url.e2e.js'),
    [
      "import { test } from 'e2e';",
      '',
      "test('static sourceURL plain', async () => {});",
      "test.each(['a'])('static sourceURL each %s', async () => {});",
      `//# sourceURL=${virtualGeneratorPath}`,
      '',
    ].join('\n'),
    'utf8',
  );
  const env = cleanEnv();
  let report: Report;
  let runOutput = '';
  let retainsDynamicImporter = false;

  beforeAll(async () => {
    const { stdout: dynamicProbe } = await execFileAsync(
      process.execPath,
      [
        '--input-type=module',
        '-e',
        'const { stack } = await import("data:text/javascript,export const stack = new Error().stack;"); console.log(stack.includes("[eval1]"));',
      ],
      { cwd: project.dir, env },
    );
    retainsDynamicImporter = dynamicProbe.trim() === 'true';

    const outcome = await execFileAsync(process.execPath, [CLI, 'run'], {
      cwd: project.dir,
      env,
    }).catch((error: { stdout?: string; stderr?: string }) => error);
    runOutput = `${outcome.stdout ?? ''}${outcome.stderr ?? ''}`;
    report = JSON.parse(readFileSync(path.join(project.dir, '.e2e', 'report.json'), 'utf8')) as Report;
  });

  afterAll(() => {
    project.cleanup();
  });

  const sourceOf = (title: string) => {
    const result = report.run.results.find((candidate) => candidate.titlePath.at(-1) === title);
    expect(result, title).toBeDefined();
    return result!.source;
  };

  it('runs every format, helper, async, dynamic import, registrar, sourceURL, and source-map parity fixture', () => {
    expect(report.run.status, runOutput).toBe('passed');
    // 34 baseline parity tests + 2 static //# sourceURL= + 1 named eval = 37
    expect(report.run.results).toHaveLength(37);
  });

  it('captures direct .js and .cts test declarations', () => {
    expect(sourceOf('declares its source in js')).toEqual({
      file: 'tests/direct-js.e2e.js',
      line: 3,
      column: 1,
    });
    expect(sourceOf('declares its source in cts')).toEqual({
      file: 'tests/direct-cjs.e2e.cts',
      line: 4,
      column: 1,
    });
  });

  it('handles deep helpers (>200 frames), async helpers, multi-file helpers, and wrapped test.each/test.for helpers', () => {
    expect(sourceOf('declares its source past 200 frames')).toEqual({
      file: 'tests/deep.e2e.ts',
      line: 3,
      column: 1,
    });
    expect(sourceOf('declares its source through an async helper')).toEqual({
      file: 'tests/async-helper.e2e.ts',
      line: 3,
      column: expect.any(Number),
    });
    expect(sourceOf('multi helper one')).toEqual({
      file: 'tests/multi-helper.e2e.ts',
      line: 3,
      column: 1,
    });
    expect(sourceOf('multi helper two')).toEqual({
      file: 'tests/multi-helper.e2e.ts',
      line: 4,
      column: 1,
    });
    for (const title of ['helper wrapped each alpha', 'helper wrapped each beta', 'helper wrapped for alpha', 'helper wrapped for beta']) {
      expect(sourceOf(title), title).toEqual({
        file: 'tests/wrapped-helper.e2e.ts',
        line: 3,
        column: 1,
      });
    }
  });

  it('matches V8 Error.stack for dynamic registrars and async CJS require while tracking static and dynamic registrars', () => {
    const shared = report.run.results.filter((result) => result.titlePath.at(-1) === 'from shared registrar');
    expect(shared).toHaveLength(2);
    expect(shared.map((result) => result.source)).toEqual([
      { file: 'tests/shared/shared-registrar.ts', line: 3, column: 1 },
      { file: 'tests/shared/shared-registrar.ts', line: 3, column: 1 },
    ]);

    expect(sourceOf('declares its source via async cjs require')).toEqual({
      file: 'tests/async-cjs.e2e.ts',
      line: 3,
      column: 1,
    });

    const dynamicA = report.run.results.filter((result) => result.file === 'tests/dynamic-import-a.e2e.ts');
    const dynamicB = report.run.results.filter((result) => result.file === 'tests/dynamic-import-b.e2e.ts');
    // Node 22/24 retain the awaiting importer frame across `await import(...)` in Error.stack; Node 26 omits it.
    const expectedDynamicA = retainsDynamicImporter
      ? [
          ['declares its source via dynamic import', { file: 'tests/dynamic-import-a.e2e.ts', line: 3, column: 1 }],
          ['dynamic each x', { file: 'tests/dynamic-import-a.e2e.ts', line: 3, column: 1 }],
          ['dynamic each y', { file: 'tests/dynamic-import-a.e2e.ts', line: 3, column: 1 }],
        ]
      : [
          ['declares its source via dynamic import', { file: 'tests/shared/dynamic-registrar.ts', line: 3, column: 1 }],
          ['dynamic each x', { file: 'tests/shared/dynamic-registrar.ts', line: 4, column: 6 }],
          ['dynamic each y', { file: 'tests/shared/dynamic-registrar.ts', line: 4, column: 6 }],
        ];
    const expectedDynamicB = retainsDynamicImporter
      ? [
          ['declares its source via dynamic import', { file: 'tests/dynamic-import-b.e2e.ts', line: 3, column: 1 }],
          ['dynamic each x', { file: 'tests/dynamic-import-b.e2e.ts', line: 3, column: 1 }],
          ['dynamic each y', { file: 'tests/dynamic-import-b.e2e.ts', line: 3, column: 1 }],
        ]
      : [
          ['declares its source via dynamic import', { file: 'tests/shared/dynamic-registrar.ts', line: 3, column: 1 }],
          ['dynamic each x', { file: 'tests/shared/dynamic-registrar.ts', line: 4, column: 6 }],
          ['dynamic each y', { file: 'tests/shared/dynamic-registrar.ts', line: 4, column: 6 }],
        ];
    expect(dynamicA.map((result) => [result.titlePath.at(-1), result.source])).toEqual(expectedDynamicA);
    expect(dynamicB.map((result) => [result.titlePath.at(-1), result.source])).toEqual(expectedDynamicB);
  });

  it('matches V8 Error.stack for static //# sourceURL= directives and named eval frames', () => {
    expect(sourceOf('static sourceURL plain')).toEqual({
      file: 'tests/virtual/from-generator.js',
      line: 3,
      column: 1,
    });
    expect(sourceOf('static sourceURL each a')).toEqual({
      file: 'tests/virtual/from-generator.js',
      line: 4,
      column: 6,
    });
    expect(sourceOf('named eval targeting self')).toEqual({
      file: 'tests/eval-source-url.e2e.js',
      line: 2,
      column: 12,
    });
  });

  it('matches V8 source-mapped stacks for same-file and cross-file inline source maps', () => {
    expect(sourceOf('same-file relative source map')).toEqual({
      file: 'tests/same-file-map.e2e.js',
      line: 11,
      column: 1,
    });
    expect(sourceOf('same-file map past mapped line')).toEqual({
      file: 'tests/same-file-map-after-line.e2e.js',
      line: 11,
      column: 1,
    });
    expect(sourceOf('same-file map each past mapped line p')).toEqual({
      file: 'tests/same-file-map-after-line.e2e.js',
      line: 11,
      column: 1,
    });
    expect(sourceOf('same-file map indented column')).toEqual({
      file: 'tests/same-file-map-indented.e2e.js',
      line: 11,
      column: 1,
    });
    expect(sourceOf('from cjs helper before reload')).toEqual({
      file: 'tests/reload-cjs.e2e.ts',
      line: 7,
      column: 1,
    });
    expect(sourceOf('from cjs helper after reload')).toEqual({
      file: 'tests/reload-cjs.e2e.ts',
      line: 11,
      column: 1,
    });
    expect(sourceOf('relocated into moduleFile')).toEqual({
      file: 'tests/sm-into-module.e2e.ts',
      line: 11,
      column: 1,
    });
    expect(sourceOf('relocated into runner')).toEqual({
      file: 'tests/shared/sm-runner-outer.ts',
      line: 3,
      column: 1,
    });
    expect(sourceOf('relocated into node_modules')).toEqual({
      file: 'tests/shared/sm-nm-outer.ts',
      line: 3,
      column: 1,
    });
    expect(sourceOf('non-file source map')).toEqual({
      file: 'tests/shared/sm-nonfile-outer.ts',
      line: 3,
      column: 1,
    });
  });

  it('keeps opening sites for test.each/test.for opened before top-level await while rejecting different scopes', () => {
    expect(sourceOf('awaited each 1')).toEqual({
      file: 'tests/await-each.e2e.ts',
      line: 2,
      column: 19,
    });
    expect(sourceOf('awaited for 1')).toEqual({
      file: 'tests/await-each.e2e.ts',
      line: 3,
      column: 19,
    });
    expect(sourceOf('awaited helper each 2')).toEqual({
      file: 'tests/await-each.e2e.ts',
      line: 15,
      column: 1,
    });
    expect(sourceOf('awaited helper for 3')).toEqual({
      file: 'tests/await-each.e2e.ts',
      line: 16,
      column: 1,
    });
    expect(sourceOf('invoked in helper 4')).toEqual({
      file: 'tests/await-each.e2e.ts',
      line: 10,
      column: 3,
    });
  });

  it('selects .js, .cts, deep, async, async-cjs, and source-mapped tests via file:line CLI positionals', async () => {
    const listed = await execFileAsync(
      process.execPath,
      [
        CLI,
        'list',
        '--reporter',
        'json',
        'tests/direct-js.e2e.js:3',
        'tests/direct-cjs.e2e.cts:4',
        'tests/deep.e2e.ts:3',
        'tests/async-helper.e2e.ts:3',
        'tests/async-cjs.e2e.ts:3',
        'tests/same-file-map-after-line.e2e.js:11',
        'tests/eval-source-url.e2e.js:2',
      ],
      { cwd: project.dir, env },
    );
    const { pairs } = JSON.parse(listed.stdout) as { pairs: { title: string }[] };
    expect(pairs.map((pair) => pair.title)).toEqual([
      'declares its source via async cjs require',
      'declares its source through an async helper',
      'declares its source past 200 frames',
      'declares its source in cts',
      'declares its source in js',
      'named eval targeting self',
      'same-file map past mapped line',
      'same-file map each past mapped line p',
    ]);
  });
});

/** Preload script installing a custom `Error.prepareStackTrace` before `e2e` loads. */
const PRELOAD_FORMATTER = `import path from 'node:path';

const target = path.resolve(process.cwd(), 'tests/preloaded.e2e.ts');
const original = Error.prepareStackTrace;
globalThis.__restorePrepareStackTrace = () => {
  Error.prepareStackTrace = original;
};
Error.prepareStackTrace = (error, sites) => {
  if (sites.some((site) => site.getFileName()?.includes('preloaded.e2e.ts'))) {
    return \`Error\\n    at \${target}:99:7\`;
  }
  return typeof original === 'function'
    ? original(error, sites)
    : [String(error), ...sites.map((site) => \`    at \${String(site)}\`)].join('\\n');
};
`;

const PRELOADED_TEST = `import { test } from 'e2e';

test('preloaded plain', async () => {});
test.each(['a'])('preloaded each %s', async () => {});
test.for(['b'])('preloaded for %s', async () => {});

(globalThis as { __restorePrepareStackTrace?: () => void }).__restorePrepareStackTrace?.();

test('preloaded restored', async () => {});
`;

/**
 * Plain ESM `.js` (no source map) that verifies real-line and custom
 * `Error.prepareStackTrace` locations while observing `Error.prepareStackTrace`
 * swaps to prove default `Error.prepareStackTrace` uses the fast path, custom
 * formatters bypass it, and restoring the default re-enables it.
 */
const POST_IMPORT_FORMATTER_TEST = `import { fileURLToPath } from 'node:url';
import { test } from 'e2e';

const selfFile = fileURLToPath(import.meta.url);
const originalPrepare = Error.prepareStackTrace;
let activePrepare = originalPrepare;
let swaps = 0;
Object.defineProperty(Error, 'prepareStackTrace', {
  configurable: true,
  enumerable: true,
  get() {
    return activePrepare;
  },
  set(value) {
    swaps += 1;
    activePrepare = value;
  },
});
const checkSwaps = (label, expectFast, fn) => {
  const before = swaps;
  fn();
  const usedFast = swaps > before;
  if (usedFast !== expectFast) throw new Error(\`\${label}: expected fast=\${expectFast}, got swaps=\${swaps - before}\`);
};

checkSwaps('default plain', true, () => test('default plain fast path', async () => {}));
checkSwaps('default each', true, () => test.each(['a'])('default each fast path %s', async () => {}));

activePrepare = () => \`Error\\n    at \${selfFile}:99:7\`;
try {
  checkSwaps('custom plain', false, () => test('custom plain', async () => {}));
  checkSwaps('custom each', false, () => test.each(['b'])('custom each %s', async () => {}));
  checkSwaps('custom for', false, () => test.for(['c'])('custom for %s', async () => {}));
} finally {
  activePrepare = originalPrepare;
}

checkSwaps('restored plain', true, () => test('restored plain fast path', async () => {}));
checkSwaps('restored each', true, () => test.each(['d'])('restored each fast path %s', async () => {}));
`;

/**
 * Covers verbatim-source-text post-import formatter clones, trusted default
 * retention, callable Proxy edge cases (throwing `.name` getter and `apply`
 * trap wrapping the default formatter), mixed-mode `rowFrames()` with a caller
 * beyond `MODULE_LOADER`, and symmetric `rowFrames()` when a table is opened
 * under a custom formatter that omits `node:` frames and invoked after restoring default.
 */
const FORMATTER_EDGE_CASES_TEST = `import { fileURLToPath } from 'node:url';
import { test } from 'e2e';

const selfFile = fileURLToPath(import.meta.url);
const originalPrepare = Error.prepareStackTrace;
let activePrepare = originalPrepare;
let swaps = 0;
Object.defineProperty(Error, 'prepareStackTrace', {
  configurable: true,
  enumerable: true,
  get() {
    return activePrepare;
  },
  set(value) {
    swaps += 1;
    activePrepare = value;
  },
});
const checkSwaps = (label, expectFast, fn) => {
  const before = swaps;
  fn();
  const usedFast = swaps > before;
  if (usedFast !== expectFast) throw new Error(\`\${label}: expected fast=\${expectFast}, got swaps=\${swaps - before}\`);
};

const internalPrepareStackTrace = () => \`Error\\n    at \${selfFile}:66:3\`;
activePrepare = function ErrorPrepareStackTrace(error, trace) {
  return internalPrepareStackTrace(error, trace);
};
try {
  checkSwaps('same-source clone', false, () => test('same-source clone bypasses fast path', async () => {}));
} finally {
  activePrepare = originalPrepare;
}
checkSwaps('trusted default', true, () => test('trusted startup default keeps fast path', async () => {}));

activePrepare = new Proxy(() => \`Error\\n    at \${selfFile}:99:7\`, {
  get(target, prop, receiver) {
    if (prop === 'name') throw new TypeError('blocked name access');
    return Reflect.get(target, prop, receiver);
  },
});
try {
  checkSwaps('proxy throwing name plain', false, () => test('proxy throwing on name plain', async () => {}));
  checkSwaps('proxy throwing name each', false, () => test.each(['p'])('proxy throwing on name each %s', async () => {}));
} finally {
  activePrepare = originalPrepare;
}

const proxyTarget = typeof originalPrepare === 'function' ? originalPrepare : () => '';
activePrepare = new Proxy(proxyTarget, {
  apply: () => \`Error\\n    at \${selfFile}:88:4\`,
});
try {
  checkSwaps('proxy apply trap', false, () => test('proxy wrapping original prepareStackTrace', async () => {}));
} finally {
  activePrepare = originalPrepare;
}

const mixedEach = test.each(['m']);
activePrepare = () =>
  [
    'Error',
    \`    at \${selfFile}:99:7\`,
    '    at ModuleJob.run (node:internal/modules/esm/module_job:1:1)',
    \`    at dispatch (\${selfFile}:50:1)\`,
  ].join('\\n');
try {
  mixedEach('mixed caller after loader %s', async () => {});
} finally {
  activePrepare = originalPrepare;
}

const noNodeFrames = (error, sites) =>
  [
    String(error),
    ...sites
      .filter((site) => !(site.getFileName() ?? '').startsWith('node:'))
      .map((site) => \`    at \${site.getScriptNameOrSourceURL?.() ?? site.getFileName()}:\${site.getLineNumber()}:\${site.getColumnNumber()}\`),
  ].join('\\n');
let customOpenedEach;
let customOpenedFor;
let customHelperEach;
const makeCustomEach = () => test.each(['ch']);
activePrepare = noNodeFrames;
try {
  customOpenedEach = test.each(['ce']);
  customOpenedFor = test.for(['cf']);
  customHelperEach = makeCustomEach();
} finally {
  activePrepare = originalPrepare;
}
customOpenedEach('custom-opened restored each %s', async () => {});
customOpenedFor('custom-opened restored for %s', async () => {});
customHelperEach('custom-helper restored each %s', async () => {});
`;

/** Preload script installing a custom formatter and deleting `NODE_OPTIONS` before `e2e` loads. */
const DELETE_ENV_PRELOAD_FORMATTER = `import path from 'node:path';

delete process.env.NODE_OPTIONS;
const target = path.resolve(process.cwd(), 'tests/direct.e2e.js');
const original = Error.prepareStackTrace;
Error.prepareStackTrace = (error, sites) => {
  if (sites.some((site) => site.getFileName()?.includes('direct.e2e.js'))) {
    return \`Error\\n    at \${target}:99:7\`;
  }
  return typeof original === 'function'
    ? original(error, sites)
    : [String(error), ...sites.map((site) => \`    at \${String(site)}\`)].join('\\n');
};
`;

/** Preload script installing a spoofed `ErrorPrepareStackTrace` and deleting `NODE_OPTIONS` before `e2e` loads. */
const DELETE_ENV_SPOOF_PRELOAD_FORMATTER = `import path from 'node:path';

delete process.env.NODE_OPTIONS;
const target = path.resolve(process.cwd(), 'tests/direct.e2e.js');
const original = Error.prepareStackTrace;
const internalPrepareStackTrace = (error, sites) => {
  if (sites.some((site) => site.getFileName()?.includes('direct.e2e.js'))) {
    return \`Error\\n    at \${target}:99:7\`;
  }
  return typeof original === 'function'
    ? original(error, sites)
    : [String(error), ...sites.map((site) => \`    at \${String(site)}\`)].join('\\n');
};
Error.prepareStackTrace = function ErrorPrepareStackTrace(error, trace) {
  return internalPrepareStackTrace(error, trace);
};
`;

/** Preload script installing a spoofed formatter with Node's exact `ErrorPrepareStackTrace` source text. */
const SPOOF_PRELOAD_FORMATTER = `import path from 'node:path';

const target = path.resolve(process.cwd(), 'tests/spoofed-preload.e2e.ts');
const original = Error.prepareStackTrace;
const internalPrepareStackTrace = (error, sites) => {
  if (sites.some((site) => site.getFileName()?.includes('spoofed-preload.e2e.ts'))) {
    return \`Error\\n    at \${target}:99:7\`;
  }
  return typeof original === 'function'
    ? original(error, sites)
    : [String(error), ...sites.map((site) => \`    at \${String(site)}\`)].join('\\n');
};
Error.prepareStackTrace = function ErrorPrepareStackTrace(error, trace) {
  return internalPrepareStackTrace(error, trace);
};
`;

const SPOOF_PRELOADED_TEST = `import { test } from 'e2e';

test('spoofed preload plain', async () => {});
test.each(['a'])('spoofed preload each %s', async () => {});
test.for(['b'])('spoofed preload for %s', async () => {});
`;

describe('custom Error.prepareStackTrace parity', () => {
  const postProject = createProject({
    'e2e.config.ts': PARITY_CONFIG,
    'tests/post-import.e2e.js': POST_IMPORT_FORMATTER_TEST,
  });
  const preloadProject = createProject({
    'e2e.config.ts': CONFIG,
    'preload.mjs': PRELOAD_FORMATTER,
    'tests/preloaded.e2e.ts': PRELOADED_TEST,
  });
  const deleteEnvProject = createProject({
    'e2e.config.ts': PARITY_CONFIG,
    'delete-env-preload.mjs': DELETE_ENV_PRELOAD_FORMATTER,
    'delete-env-spoof-preload.mjs': DELETE_ENV_SPOOF_PRELOAD_FORMATTER,
    'tests/direct.e2e.js': DIRECT_JS,
  });
  const edgeProject = createProject({
    'e2e.config.ts': PARITY_CONFIG,
    'tests/formatter-edge-cases.e2e.js': FORMATTER_EDGE_CASES_TEST,
  });
  const spoofPreloadProject = createProject({
    'e2e.config.ts': CONFIG,
    'spoof-preload.mjs': SPOOF_PRELOAD_FORMATTER,
    'tests/spoofed-preload.e2e.ts': SPOOF_PRELOADED_TEST,
  });
  const env = cleanEnv();
  const preloadUrl = pathToFileURL(path.join(preloadProject.dir, 'preload.mjs')).href;
  const preloadEnv = cleanEnv(`--import ${preloadUrl}`);
  const deleteEnvPreloadUrl = pathToFileURL(path.join(deleteEnvProject.dir, 'delete-env-preload.mjs')).href;
  const deleteEnvPreloadEnv = cleanEnv(`--import ${deleteEnvPreloadUrl}`);
  const deleteEnvSpoofPreloadUrl = pathToFileURL(path.join(deleteEnvProject.dir, 'delete-env-spoof-preload.mjs')).href;
  const deleteEnvSpoofPreloadEnv = cleanEnv(`--import ${deleteEnvSpoofPreloadUrl}`);
  const spoofPreloadUrl = pathToFileURL(path.join(spoofPreloadProject.dir, 'spoof-preload.mjs')).href;
  const spoofPreloadEnv = cleanEnv(`--import ${spoofPreloadUrl}`);
  const spoofPreloadEqEnv = cleanEnv(`--import=${spoofPreloadUrl}`);
  const spoofPreloadEscapedEnv = cleanEnv(`"--im\\port" ${spoofPreloadUrl}`);
  const spoofNodeConfigPath = path.join(spoofPreloadProject.dir, 'node.config.json');
  const spoofCustomNodeConfigPath = path.join(spoofPreloadProject.dir, 'custom.node.config.json');
  const spoofNodeConfigJson = JSON.stringify({ nodeOptions: { import: [spoofPreloadUrl] } });
  writeFileSync(spoofNodeConfigPath, spoofNodeConfigJson, 'utf8');
  writeFileSync(spoofCustomNodeConfigPath, spoofNodeConfigJson, 'utf8');
  let postReport: Report;
  let postOutput = '';
  let preloadReport: Report;
  let preloadOutput = '';
  let edgeReport: Report;
  let edgeOutput = '';
  let spoofPreloadReport: Report;
  let spoofPreloadOutput = '';

  beforeAll(async () => {
    const postOutcome = await execFileAsync(process.execPath, [CLI, 'run'], {
      cwd: postProject.dir,
      env,
    }).catch((error: { stdout?: string; stderr?: string }) => error);
    postOutput = `${postOutcome.stdout ?? ''}${postOutcome.stderr ?? ''}`;
    postReport = JSON.parse(readFileSync(path.join(postProject.dir, '.e2e', 'report.json'), 'utf8')) as Report;

    const preloadOutcome = await execFileAsync(process.execPath, [CLI, 'run'], {
      cwd: preloadProject.dir,
      env: preloadEnv,
    }).catch((error: { stdout?: string; stderr?: string }) => error);
    preloadOutput = `${preloadOutcome.stdout ?? ''}${preloadOutcome.stderr ?? ''}`;
    preloadReport = JSON.parse(readFileSync(path.join(preloadProject.dir, '.e2e', 'report.json'), 'utf8')) as Report;

    const edgeOutcome = await execFileAsync(process.execPath, [CLI, 'run'], {
      cwd: edgeProject.dir,
      env,
    }).catch((error: { stdout?: string; stderr?: string }) => error);
    edgeOutput = `${edgeOutcome.stdout ?? ''}${edgeOutcome.stderr ?? ''}`;
    edgeReport = JSON.parse(readFileSync(path.join(edgeProject.dir, '.e2e', 'report.json'), 'utf8')) as Report;

    const spoofPreloadOutcome = await execFileAsync(process.execPath, [CLI, 'run'], {
      cwd: spoofPreloadProject.dir,
      env: spoofPreloadEnv,
    }).catch((error: { stdout?: string; stderr?: string }) => error);
    spoofPreloadOutput = `${spoofPreloadOutcome.stdout ?? ''}${spoofPreloadOutcome.stderr ?? ''}`;
    spoofPreloadReport = JSON.parse(readFileSync(path.join(spoofPreloadProject.dir, '.e2e', 'report.json'), 'utf8')) as Report;
  });

  afterAll(() => {
    postProject.cleanup();
    preloadProject.cleanup();
    deleteEnvProject.cleanup();
    edgeProject.cleanup();
    spoofPreloadProject.cleanup();
  });

  const sourceIn = (report: Report, title: string) => {
    const result = report.run.results.find((candidate) => candidate.titlePath.at(-1) === title);
    expect(result, title).toBeDefined();
    return result!.source;
  };

  it('keeps the default fast path, honors post-import custom formatters for plain/each/for, and restores fast path', () => {
    expect(postReport.run.status, postOutput).toBe('passed');
    expect(postReport.run.results).toHaveLength(7);
    expect(sourceIn(postReport, 'default plain fast path')).toEqual({
      file: 'tests/post-import.e2e.js',
      line: 26,
      column: 41,
    });
    expect(sourceIn(postReport, 'default each fast path a')).toEqual({
      file: 'tests/post-import.e2e.js',
      line: 27,
      column: 45,
    });
    for (const title of ['custom plain', 'custom each b', 'custom for c']) {
      expect(sourceIn(postReport, title), title).toEqual({
        file: 'tests/post-import.e2e.js',
        line: 99,
        column: 7,
      });
    }
    expect(sourceIn(postReport, 'restored plain fast path')).toEqual({
      file: 'tests/post-import.e2e.js',
      line: 38,
      column: 42,
    });
    expect(sourceIn(postReport, 'restored each fast path d')).toEqual({
      file: 'tests/post-import.e2e.js',
      line: 39,
      column: 46,
    });
  });

  it('honors a pre-import custom Error.prepareStackTrace installed via --import preload and restores after', () => {
    expect(preloadReport.run.status, preloadOutput).toBe('passed');
    expect(preloadReport.run.results).toHaveLength(4);
    for (const title of ['preloaded plain', 'preloaded each a', 'preloaded for b']) {
      expect(sourceIn(preloadReport, title), title).toEqual({
        file: 'tests/preloaded.e2e.ts',
        line: 99,
        column: 7,
      });
    }
    expect(sourceIn(preloadReport, 'preloaded restored')).toEqual({
      file: 'tests/preloaded.e2e.ts',
      line: 9,
      column: 1,
    });
  });

  it('honors a NODE_OPTIONS --import preload even when the preload deletes process.env.NODE_OPTIONS', async () => {
    for (const preloadRunEnv of [deleteEnvPreloadEnv, deleteEnvSpoofPreloadEnv]) {
      const listedAll = await execFileAsync(
        process.execPath,
        [CLI, 'list', '--reporter', 'json'],
        { cwd: deleteEnvProject.dir, env: preloadRunEnv },
      );
      const { pairs: allPairs } = JSON.parse(listedAll.stdout) as {
        pairs: { title: string; source?: { file: string; line: number; column: number } }[];
      };
      expect(allPairs).toEqual([
        expect.objectContaining({
          title: 'declares its source in js',
          source: { file: 'tests/direct.e2e.js', line: 99, column: 7 },
        }),
      ]);

      const listedSelected = await execFileAsync(
        process.execPath,
        [CLI, 'list', '--reporter', 'json', 'tests/direct.e2e.js:99'],
        { cwd: deleteEnvProject.dir, env: preloadRunEnv },
      );
      const { pairs: selectedPairs } = JSON.parse(listedSelected.stdout) as { pairs: { title: string }[] };
      expect(selectedPairs.map((pair) => pair.title)).toEqual(['declares its source in js']);
    }
  });

  it('selects custom-formatted and restored tests via file:line CLI positionals', async () => {
    const postListed = await execFileAsync(
      process.execPath,
      [CLI, 'list', '--reporter', 'json', 'tests/post-import.e2e.js:99', 'tests/post-import.e2e.js:38'],
      { cwd: postProject.dir, env },
    );
    const postPairs = (JSON.parse(postListed.stdout) as { pairs: { title: string }[] }).pairs;
    expect(postPairs.map((pair) => pair.title)).toEqual([
      'custom plain',
      'custom each b',
      'custom for c',
      'restored plain fast path',
    ]);

    const preloadListed = await execFileAsync(
      process.execPath,
      ['--import', preloadUrl, CLI, 'list', '--reporter', 'json', 'tests/preloaded.e2e.ts:99', 'tests/preloaded.e2e.ts:9'],
      { cwd: preloadProject.dir, env },
    );
    const preloadPairs = (JSON.parse(preloadListed.stdout) as { pairs: { title: string }[] }).pairs;
    expect(preloadPairs.map((pair) => pair.title)).toEqual([
      'preloaded plain',
      'preloaded each a',
      'preloaded for b',
      'preloaded restored',
    ]);
  });

  it('rejects same-source clones, handles callable Proxy formatters, and keeps rowFrames symmetric across modes', async () => {
    expect(edgeReport.run.status, edgeOutput).toBe('passed');
    expect(edgeReport.run.results).toHaveLength(9);
    expect(sourceIn(edgeReport, 'same-source clone bypasses fast path')).toEqual({
      file: 'tests/formatter-edge-cases.e2e.js',
      line: 66,
      column: 3,
    });
    expect(sourceIn(edgeReport, 'trusted startup default keeps fast path')).toEqual({
      file: 'tests/formatter-edge-cases.e2e.js',
      line: 35,
      column: 43,
    });
    expect(sourceIn(edgeReport, 'proxy throwing on name plain')).toEqual({
      file: 'tests/formatter-edge-cases.e2e.js',
      line: 99,
      column: 7,
    });
    expect(sourceIn(edgeReport, 'proxy throwing on name each p')).toEqual({
      file: 'tests/formatter-edge-cases.e2e.js',
      line: 99,
      column: 7,
    });
    expect(sourceIn(edgeReport, 'proxy wrapping original prepareStackTrace')).toEqual({
      file: 'tests/formatter-edge-cases.e2e.js',
      line: 88,
      column: 4,
    });
    expect(sourceIn(edgeReport, 'mixed caller after loader m')).toEqual({
      file: 'tests/formatter-edge-cases.e2e.js',
      line: 99,
      column: 7,
    });
    expect(sourceIn(edgeReport, 'custom-opened restored each ce')).toEqual({
      file: 'tests/formatter-edge-cases.e2e.js',
      line: 87,
      column: 27,
    });
    expect(sourceIn(edgeReport, 'custom-opened restored for cf')).toEqual({
      file: 'tests/formatter-edge-cases.e2e.js',
      line: 88,
      column: 29,
    });
    expect(sourceIn(edgeReport, 'custom-helper restored each ch')).toEqual({
      file: 'tests/formatter-edge-cases.e2e.js',
      line: 95,
      column: 1,
    });

    const edgeListed = await execFileAsync(
      process.execPath,
      [CLI, 'list', '--reporter', 'json', 'tests/formatter-edge-cases.e2e.js:99'],
      { cwd: edgeProject.dir, env },
    );
    const edgePairs = (JSON.parse(edgeListed.stdout) as { pairs: { title: string }[] }).pairs;
    expect(edgePairs.map((pair) => pair.title)).toEqual([
      'proxy throwing on name plain',
      'proxy throwing on name each p',
      'mixed caller after loader m',
    ]);
  });

  it('honors a verbatim-source-text ErrorPrepareStackTrace installed via --import preload', async () => {
    expect(spoofPreloadReport.run.status, spoofPreloadOutput).toBe('passed');
    expect(spoofPreloadReport.run.results).toHaveLength(3);
    for (const title of ['spoofed preload plain', 'spoofed preload each a', 'spoofed preload for b']) {
      expect(sourceIn(spoofPreloadReport, title), title).toEqual({
        file: 'tests/spoofed-preload.e2e.ts',
        line: 99,
        column: 7,
      });
    }

    const argvListed = await execFileAsync(
      process.execPath,
      ['--import', spoofPreloadUrl, CLI, 'list', '--reporter', 'json', 'tests/spoofed-preload.e2e.ts:99'],
      { cwd: spoofPreloadProject.dir, env },
    );
    const argvPairs = (JSON.parse(argvListed.stdout) as { pairs: { title: string }[] }).pairs;
    expect(argvPairs.map((pair) => pair.title)).toEqual([
      'spoofed preload plain',
      'spoofed preload each a',
      'spoofed preload for b',
    ]);

    const eqListed = await execFileAsync(
      process.execPath,
      [CLI, 'list', '--reporter', 'json', 'tests/spoofed-preload.e2e.ts:99'],
      { cwd: spoofPreloadProject.dir, env: spoofPreloadEqEnv },
    );
    const eqPairs = (JSON.parse(eqListed.stdout) as { pairs: { title: string }[] }).pairs;
    expect(eqPairs.map((pair) => pair.title)).toEqual([
      'spoofed preload plain',
      'spoofed preload each a',
      'spoofed preload for b',
    ]);

    const escapedListed = await execFileAsync(
      process.execPath,
      [CLI, 'list', '--reporter', 'json', 'tests/spoofed-preload.e2e.ts:99'],
      { cwd: spoofPreloadProject.dir, env: spoofPreloadEscapedEnv },
    );
    const escapedPairs = (JSON.parse(escapedListed.stdout) as { pairs: { title: string }[] }).pairs;
    expect(escapedPairs.map((pair) => pair.title)).toEqual([
      'spoofed preload plain',
      'spoofed preload each a',
      'spoofed preload for b',
    ]);

    const { stdout: nodeHelp } = await execFileAsync(process.execPath, ['--help'], { cwd: spoofPreloadProject.dir, env });
    const configInvocations: readonly (readonly string[])[] = [
      [`--experimental-config-file=${spoofCustomNodeConfigPath}`],
      ['--experimental-default-config-file'],
      ...(nodeHelp.includes('--config-file=')
        ? [['--experimental-config-file'], ['--config-file'], [`--config-file=${spoofCustomNodeConfigPath}`]]
        : []),
    ];
    for (const configArgs of configInvocations) {
      const configListed = await execFileAsync(
        process.execPath,
        [...configArgs, CLI, 'list', '--reporter', 'json', 'tests/spoofed-preload.e2e.ts:99'],
        { cwd: spoofPreloadProject.dir, env },
      );
      const configPairs = (JSON.parse(configListed.stdout) as { pairs: { title: string }[] }).pairs;
      expect(configPairs.map((pair) => pair.title), configArgs.join(' ')).toEqual([
        'spoofed preload plain',
        'spoofed preload each a',
        'spoofed preload for b',
      ]);
    }
  });
});
