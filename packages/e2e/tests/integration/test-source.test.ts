/**
 * A test's reported source is where the test file declared it. The runner
 * reads it off a stack whose frames for its own code, once source-mapped,
 * point at `src/` while the running module lives in `dist/`; those frames must
 * never win, and neither may a project helper that wraps `test()`. The built
 * CLI is spawned because a vitest fork reports raw transformed positions,
 * while a plain Node process maps them as users see.
 */

import { execFile } from 'node:child_process';
import { readFileSync } from 'node:fs';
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
      env: { ...process.env, CI: '' },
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
    const env = { ...process.env, CI: '' };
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
      env: { ...process.env, CI: '' },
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
  const env = { ...process.env, CI: '' };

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
    'support/reloadable.cjs': RELOADABLE_CJS,
    'tests/shared/dynamic-registrar.ts': DYNAMIC_REGISTRAR,
    'tests/shared/cjs-registrar.cjs': CJS_REGISTRAR,
    'tests/shared/shared-registrar.ts': SHARED_REGISTRAR,
    'tests/shared/sm-runner-outer.ts': SM_RUNNER_OUTER,
    'tests/shared/sm-nm-outer.ts': SM_NM_OUTER,
    'tests/direct-js.e2e.js': DIRECT_JS,
    'tests/direct-cjs.e2e.cts': DIRECT_CTS,
    'tests/deep.e2e.ts': DEEP_TEST,
    'tests/async-helper.e2e.ts': ASYNC_TEST,
    'tests/async-cjs.e2e.ts': ASYNC_CJS_TEST,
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
  });
  const env = { ...process.env, CI: '' };
  let report: Report;
  let runOutput = '';

  beforeAll(async () => {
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

  it('runs every format, helper, async, dynamic import, registrar, and source-map parity fixture', () => {
    expect(report.run.status, runOutput).toBe('passed');
    // 1 js + 1 cts + 1 deep + 1 async + 1 async-cjs + 3*2 dynamic + 1*2 shared registrar + 2 multi + 4 wrapped helper + 2 reload-cjs + 7 source-map = 28
    expect(report.run.results).toHaveLength(28);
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
    expect(dynamicA.map((result) => [result.titlePath.at(-1), result.source])).toEqual([
      ['declares its source via dynamic import', { file: 'tests/shared/dynamic-registrar.ts', line: 3, column: 1 }],
      ['dynamic each x', { file: 'tests/shared/dynamic-registrar.ts', line: 4, column: 6 }],
      ['dynamic each y', { file: 'tests/shared/dynamic-registrar.ts', line: 4, column: 6 }],
    ]);
    expect(dynamicB.map((result) => [result.titlePath.at(-1), result.source])).toEqual([
      ['declares its source via dynamic import', { file: 'tests/shared/dynamic-registrar.ts', line: 3, column: 1 }],
      ['dynamic each x', { file: 'tests/shared/dynamic-registrar.ts', line: 4, column: 6 }],
      ['dynamic each y', { file: 'tests/shared/dynamic-registrar.ts', line: 4, column: 6 }],
    ]);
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
      'same-file map past mapped line',
      'same-file map each past mapped line p',
    ]);
  });
});
