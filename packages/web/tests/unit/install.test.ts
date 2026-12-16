import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { chromium, firefox, webkit } from 'playwright-core';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { browserCheck, ensureBrowsersInstalled, installArgs } from '../../src/install.ts';
import type { BrowserName } from '../../src/browser-connection.ts';

describe('browserCheck', () => {
  const firstRun = [
    { id: 'browser', status: 'warn', message: 'firefox is not installed; the first run downloads it, or run "npx @e2e-dev/web install firefox" now' },
  ];

  it('passes an installed browser, warns of a first-run download, and reports nothing it cannot tell', async () => {
    expect(await browserCheck('chromium', {}, false, () => true, () => [])).toEqual([{ id: 'browser', status: 'pass', message: 'chromium is installed' }]);
    // A detection that answers later is read for its verdict, not its promise.
    expect(await browserCheck('firefox', {}, false, async () => false)).toEqual(firstRun);
    expect(await browserCheck('chromium', {}, false, () => undefined)).toEqual([]);
  });

  it('fails an installed browser whose system libraries do not resolve, with the install that adds them', async () => {
    expect(await browserCheck('chromium', {}, false, () => true, () => ['libnss3.so', 'libgbm.so.1'])).toEqual([
      {
        id: 'browser',
        status: 'fail',
        message:
          'chromium cannot launch: 2 system libraries are missing (libnss3.so, libgbm.so.1); run "npx @e2e-dev/web install chromium --with-deps" (pnpm: "pnpm exec e2e-web install chromium --with-deps")',
      },
    ]);
    expect(await browserCheck('chromium', {}, false, () => true, async () => [])).toEqual([{ id: 'browser', status: 'pass', message: 'chromium is installed' }]);
  });

  it('does not look for libraries of a browser that is not installed', async () => {
    const asked: BrowserName[] = [];
    const missing = (name: BrowserName) => {
      asked.push(name);
      return ['libnss3.so'];
    };
    expect(await browserCheck('firefox', {}, false, () => false, missing)).toEqual(firstRun);
    expect(await browserCheck('firefox', {}, false, () => undefined, missing)).toEqual([]);
    expect(asked).toEqual([]);
  });
});

describe('ensureBrowsersInstalled', () => {
  it('does nothing when every browser is installed', async () => {
    const installed: BrowserName[][] = [];
    const logs: string[] = [];
    await ensureBrowsersInstalled(['chromium', 'firefox'], {
      log: (line) => logs.push(line),
      isInstalled: () => true,
      install: async (names) => {
        installed.push([...names]);
      },
    });
    expect(installed).toEqual([]);
    expect(logs).toEqual([]);
  });

  it('installs missing browsers once, deduplicated', async () => {
    const installed: BrowserName[][] = [];
    const logs: string[] = [];
    await ensureBrowsersInstalled(['chromium', 'firefox', 'chromium'], {
      log: (line) => logs.push(line),
      isInstalled: (name) => name === 'firefox',
      install: async (names) => {
        installed.push([...names]);
      },
    });
    expect(installed).toEqual([['chromium']]);
    expect(logs[0]).toContain('chromium');
    expect(logs[0]).not.toContain('firefox');
  });

  it('hands the progress log, the signal, and the run mode to the installer', async () => {
    const logs: string[] = [];
    const controller = new AbortController();
    const contexts: { headed: boolean }[] = [];
    await ensureBrowsersInstalled(['chromium'], {
      log: (line) => logs.push(line),
      isInstalled: () => false,
      signal: controller.signal,
      headed: true,
      install: async (_names, context) => {
        expect(context.signal).toBe(controller.signal);
        contexts.push({ headed: context.headed });
        context.log('|■■■■    |  50% of 171 MiB');
      },
    });
    expect(logs).toContain('|■■■■    |  50% of 171 MiB');
    expect(contexts[0]?.headed).toBe(true);
  });

  it('defers to the installer when the run points at another browser cache', async () => {
    // The default detection cannot see a cache this process was not started
    // with, so it declines a verdict: the CLI runs with the run's environment
    // and is a no-op when the cache is already complete, and the headline is
    // not printed because nothing is known to be missing.
    const env = { ...process.env, PLAYWRIGHT_BROWSERS_PATH: '/elsewhere/browsers' };
    const installed: BrowserName[][] = [];
    const logs: string[] = [];
    await ensureBrowsersInstalled(['chromium'], {
      log: (line) => logs.push(line),
      env,
      install: async (names, context) => {
        installed.push([...names]);
        expect(context.env['PLAYWRIGHT_BROWSERS_PATH']).toBe('/elsewhere/browsers');
      },
    });
    expect(installed).toEqual([['chromium']]);
    expect(logs).toEqual([]);
  });

  it('does not collect the browsers the declared cache holds', async () => {
    // The run spawns the install with the cache it was pointed at, and that
    // command removes every revision no installed Playwright declares. Those
    // revisions belong to the other tools sharing that cache.
    const contexts: { env: NodeJS.ProcessEnv }[] = [];
    await ensureBrowsersInstalled(['chromium'], {
      log: () => {},
      isInstalled: () => false,
      install: async (_names, context) => {
        contexts.push({ env: context.env });
      },
    });
    expect(contexts[0]?.env['PLAYWRIGHT_SKIP_BROWSER_GC']).toBe('1');
  });

  it('keeps a browser collection the caller asked for', async () => {
    const contexts: { env: NodeJS.ProcessEnv }[] = [];
    await ensureBrowsersInstalled(['chromium'], {
      log: () => {},
      isInstalled: () => false,
      env: { ...process.env, PLAYWRIGHT_SKIP_BROWSER_GC: '0' },
      install: async (_names, context) => {
        contexts.push({ env: context.env });
      },
    });
    expect(contexts[0]?.env['PLAYWRIGHT_SKIP_BROWSER_GC']).toBe('0');
  });

  it('asks for the shell only on a headless chromium run', () => {
    // The assertion the install runs on: a headless chromium run launches the
    // shell, so `--only-shell` keeps the full build out of its download. A headed
    // run launches the full build, and so does a browser that has no shell.
    expect(installArgs(['chromium'], false)).toEqual(['--only-shell', 'chromium']);
    expect(installArgs(['chromium'], true)).toEqual(['chromium']);
    expect(installArgs(['firefox'], false)).toEqual(['firefox']);
    expect(installArgs(['chromium', 'firefox'], false)).toEqual(['--only-shell', 'chromium', 'firefox']);
  });

  // The bug lived in the built-in detection, so it is exercised against a real
  // browser cache rather than an injected verdict. Playwright resolves its cache
  // when it is first loaded and this file has already loaded it, so the real
  // function runs in a child process started with the environment set up here.
  describe('the built-in detection', () => {
    // The revision the installed Playwright declares: the reported executable
    // names it, and a cache under another revision is not the one a run reads.
    const reported = chromium.executablePath();
    const revision = reported.slice(reported.lastIndexOf('chromium-') + 'chromium-'.length).split(path.sep)[0] ?? '';
    const hostBrowsersPath = reported.slice(0, reported.lastIndexOf(`${path.sep}chromium-`));
    const firefoxReported = firefox.executablePath();
    const firefoxRelative = path.relative(hostBrowsersPath, firefoxReported);
    const webkitReported = webkit.executablePath();
    const webkitRelative = path.relative(hostBrowsersPath, webkitReported);
    // The child runs the built package, the same one a user gets, so the check it
    // exercises is the one that ships.
    const built = createRequire(import.meta.url).resolve('../../dist/install.js');
    const builtUrl = pathToFileURL(built).href;
    const packageDir = path.dirname(createRequire(import.meta.url).resolve('playwright-core/package.json'));
    // The manifest fast path is intentionally narrowed to Linux x64/arm64; other
    // hosts (notably macOS under Rosetta and Windows) fall back to Playwright.
    const fastPathSupported = process.platform === 'linux' && (process.arch === 'x64' || process.arch === 'arm64');
    let cache = '';
    let previous: string | undefined;

    /** Clones `process.env` with Playwright cache, CWD, and platform override variables cleared before applying `overrides`. */
    const isolatedEnv = (overrides: Readonly<Record<string, string | undefined>> = {}): NodeJS.ProcessEnv => {
      const env: NodeJS.ProcessEnv = { ...process.env };
      for (const key of [
        'PLAYWRIGHT_BROWSERS_PATH',
        'npm_config_playwright_browsers_path',
        'npm_package_config_playwright_browsers_path',
        'PLAYWRIGHT_HOST_PLATFORM_OVERRIDE',
        'npm_config_playwright_host_platform_override',
        'npm_package_config_playwright_host_platform_override',
        'INIT_CWD',
        'npm_config_init_cwd',
        'npm_package_config_init_cwd',
      ]) {
        delete env[key];
      }
      for (const [key, value] of Object.entries(overrides)) {
        if (value === undefined) delete env[key];
        else env[key] = value;
      }
      return env;
    };

    /** Runs the built-in check in a process that loaded Playwright with this cache; true when nothing would install. */
    const verdict = (headed: boolean): boolean => {
      const probe = path.join(cache, 'probe.mjs');
      writeFileSync(
        probe,
        `import { ensureBrowsersInstalled } from ${JSON.stringify(builtUrl)};
let value = true;
const logs = [];
await ensureBrowsersInstalled(['chromium'], {
  headed: ${String(headed)},
  log: (line) => logs.push(line),
  install: async () => { value = logs.length > 0 ? false : undefined; },
});
console.log(String(value));
`,
      );
      const child = spawnSync(process.execPath, [probe], {
        encoding: 'utf8',
        cwd: path.dirname(path.dirname(packageDir)),
        env: { ...process.env, PLAYWRIGHT_BROWSERS_PATH: cache },
      });
      if (child.status !== 0) throw new Error(`the detection probe failed: ${child.stderr}`);
      expect(child.stdout.trim()).not.toBe('undefined');
      return child.stdout.trim() === 'true';
    };

    interface HookProbeOptions {
      readonly env?: NodeJS.ProcessEnv;
      readonly cwd?: string;
      readonly playwrightPackageJsonUrl?: string;
    }

    interface HookProbeResult {
      readonly installed: boolean | null;
      readonly loadedPlaywright: boolean;
      readonly asked: string[];
    }

    /**
     * Runs `ensureBrowsersInstalled` and `missingBrowserLibraries` in a fresh child
     * with `node:module` `registerHooks` installed before importing the built module,
     * reporting whether `playwright-core` was imported and which executable paths were probed.
     */
    const runHookProbe = (browser: BrowserName, headed: boolean, options: HookProbeOptions = {}): HookProbeResult => {
      const script = path.join(cache, 'hook-probe.mjs');
      const redirectedManifest = options.playwrightPackageJsonUrl ?? null;
      writeFileSync(
        script,
        `import { registerHooks } from 'node:module';

const redirectedManifest = ${JSON.stringify(redirectedManifest)};
let loadedPlaywright = false;
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (redirectedManifest !== null && specifier === 'playwright-core/package.json') {
      return { url: redirectedManifest, shortCircuit: true };
    }
    const result = nextResolve(specifier, context);
    const isManifest =
      specifier === 'playwright-core/package.json' || result.url.endsWith('/playwright-core/package.json');
    if (
      !isManifest &&
      (specifier === 'playwright-core' ||
        specifier.startsWith('playwright-core/') ||
        result.url.includes('/playwright-core/'))
    ) {
      loadedPlaywright = true;
    }
    return result;
  },
  load(url, context, nextLoad) {
    if (url.includes('/playwright-core/')) loadedPlaywright = true;
    return nextLoad(url, context);
  },
});

const { ensureBrowsersInstalled, missingBrowserLibraries } = await import(${JSON.stringify(builtUrl)});
let installed = true;
const logs = [];
await ensureBrowsersInstalled([${JSON.stringify(browser)}], {
  headed: ${String(headed)},
  log: (line) => logs.push(line),
  install: async () => { installed = logs.length > 0 ? false : undefined; },
});
const asked = [];
await missingBrowserLibraries(${JSON.stringify(browser)}, process.env, ${String(headed)}, {
  platform: 'linux',
  ldd: async (file) => { asked.push(file); return ''; },
});
console.log(JSON.stringify({ installed: installed === undefined ? null : installed, loadedPlaywright, asked }));
`,
      );
      const child = spawnSync(process.execPath, [script], {
        encoding: 'utf8',
        cwd: options.cwd ?? path.dirname(path.dirname(packageDir)),
        env: options.env ?? isolatedEnv({ PLAYWRIGHT_BROWSERS_PATH: cache }),
      });
      if (child.status !== 0) throw new Error(`the hook probe failed: ${child.stderr}`);
      return JSON.parse(child.stdout) as HookProbeResult;
    };

    interface MismatchProbeResult {
      readonly checks: unknown[];
      readonly installed: BrowserName[][];
      readonly logs: string[];
      readonly asked: string[];
      readonly loadedPlaywright: boolean;
    }

    /**
     * Runs `browserCheck`, `ensureBrowsersInstalled`, and `missingBrowserLibraries`
     * in a child started with `processEnv` while passing `callEnv`, reporting verdicts
     * and whether `playwright-core` was loaded.
     */
    const runMismatchProbe = (
      processEnv: NodeJS.ProcessEnv,
      callEnv: NodeJS.ProcessEnv,
      cwd: string = path.dirname(path.dirname(packageDir)),
    ): MismatchProbeResult => {
      const script = path.join(cache, 'mismatch-probe.mjs');
      writeFileSync(
        script,
        `import { registerHooks } from 'node:module';

let loadedPlaywright = false;
registerHooks({
  resolve(specifier, context, nextResolve) {
    const result = nextResolve(specifier, context);
    const isManifest =
      specifier === 'playwright-core/package.json' || result.url.endsWith('/playwright-core/package.json');
    if (
      !isManifest &&
      (specifier === 'playwright-core' ||
        specifier.startsWith('playwright-core/') ||
        result.url.includes('/playwright-core/'))
    ) {
      loadedPlaywright = true;
    }
    return result;
  },
  load(url, context, nextLoad) {
    if (url.includes('/playwright-core/')) loadedPlaywright = true;
    return nextLoad(url, context);
  },
});

const { browserCheck, ensureBrowsersInstalled, missingBrowserLibraries } = await import(${JSON.stringify(builtUrl)});
const callEnv = ${JSON.stringify(callEnv)};
const checks = await browserCheck('chromium', callEnv, false);
const installed = [];
const logs = [];
await ensureBrowsersInstalled(['chromium'], {
  env: callEnv,
  log: (line) => logs.push(line),
  install: async (names) => { installed.push([...names]); },
});
const asked = [];
await missingBrowserLibraries('chromium', callEnv, false, {
  platform: 'linux',
  ldd: async (file) => { asked.push(file); return ''; },
});
console.log(JSON.stringify({ checks, installed, logs, asked, loadedPlaywright }));
`,
      );
      const child = spawnSync(process.execPath, [script], {
        encoding: 'utf8',
        cwd,
        env: processEnv,
      });
      if (child.status !== 0) throw new Error(`the mismatch probe failed: ${child.stderr}`);
      return JSON.parse(child.stdout) as MismatchProbeResult;
    };

    // This platform's paths inside each build's directory, e.g. `chrome-linux64/chrome`
    // and `chrome-headless-shell-linux64/chrome-headless-shell`.
    const buildDir = `${path.sep}chromium-${revision}${path.sep}`;
    const fullRelative = reported.slice(reported.lastIndexOf(buildDir) + buildDir.length);
    const platformDir = fullRelative.split(path.sep)[0] ?? '';
    const shellRelative = path.join(
      platformDir.replace(/^chrome-/, 'chrome-headless-shell-'),
      process.platform === 'win32' ? 'chrome-headless-shell.exe' : 'chrome-headless-shell',
    );

    /** Lays out the named builds under `root`, each with its completion marker. */
    const layIn = (root: string, ...builds: readonly ('shell' | 'full' | 'firefox' | 'webkit')[]): void => {
      for (const build of builds) {
        const relative =
          build === 'shell'
            ? path.join(`chromium_headless_shell-${revision}`, shellRelative)
            : build === 'full'
              ? path.join(`chromium-${revision}`, fullRelative)
              : build === 'firefox'
                ? firefoxRelative
                : webkitRelative;
        const dir = relative.split(path.sep)[0] ?? '';
        const exe = path.join(root, relative);
        mkdirSync(path.dirname(exe), { recursive: true });
        writeFileSync(exe, '');
        writeFileSync(path.join(root, dir, 'INSTALLATION_COMPLETE'), '');
      }
    };

    /** Lays out the builds named, each with its completion marker. */
    const lay = (...builds: readonly ('shell' | 'full' | 'firefox' | 'webkit')[]): void => {
      layIn(cache, ...builds);
    };

    beforeEach(() => {
      cache = mkdtempSync(path.join(tmpdir(), 'e2e-browsers-'));
      previous = process.env['PLAYWRIGHT_BROWSERS_PATH'];
    });

    afterEach(() => {
      if (previous === undefined) delete process.env['PLAYWRIGHT_BROWSERS_PATH'];
      else process.env['PLAYWRIGHT_BROWSERS_PATH'] = previous;
      rmSync(cache, { recursive: true, force: true });
    });

    it('reads a shell-only cache as installed for a headless run', () => {
      // The full build executablePath() names is absent, which is what a run with
      // only the shell installed looks like.
      lay('shell');
      expect(verdict(false)).toBe(true);
    });

    it('reads a shell-only cache as missing for a headed run', () => {
      // A headed run launches the full build, and the shell is not that build.
      lay('shell');
      expect(verdict(true)).toBe(false);
    });

    it('reads a full-build-only cache as installed for a headed run', () => {
      lay('full');
      expect(verdict(true)).toBe(true);
    });

    it('reads a full-build-only cache as missing for a headless run', () => {
      // `playwright install --no-shell` leaves exactly this, and the headless
      // launch would then fail on the shell it never got.
      lay('full');
      expect(verdict(false)).toBe(false);
    });

    /** Runs the built library check in such a process with a stubbed ldd; resolves to the files it asked about and its answer. */
    const libraries = (headed: boolean): { asked: string[]; missing: string[] } => {
      const probe = path.join(cache, 'libraries.mjs');
      writeFileSync(
        probe,
        `import { missingBrowserLibraries } from ${JSON.stringify(builtUrl)};
const asked = [];
const missing = await missingBrowserLibraries('chromium', process.env, ${String(headed)}, {
  platform: 'linux',
  ldd: async (file) => { asked.push(file); return '\\tlibnss3.so => not found\\n'; },
});
console.log(JSON.stringify({ asked, missing }));
`,
      );
      const child = spawnSync(process.execPath, [probe], {
        encoding: 'utf8',
        cwd: path.dirname(path.dirname(packageDir)),
        env: { ...process.env, PLAYWRIGHT_BROWSERS_PATH: cache },
      });
      if (child.status !== 0) throw new Error(`the library probe failed: ${child.stderr}`);
      return JSON.parse(child.stdout) as { asked: string[]; missing: string[] };
    };

    it('checks the libraries of the build the run launches', () => {
      lay('shell', 'full');
      expect(libraries(false)).toEqual({ asked: [path.join(cache, `chromium_headless_shell-${revision}`, shellRelative)], missing: ['libnss3.so'] });
      expect(libraries(true)).toEqual({ asked: [path.join(cache, `chromium-${revision}`, fullRelative)], missing: ['libnss3.so'] });
    });

    it('checks no libraries of a build that is not installed', () => {
      lay('full');
      expect(libraries(false)).toEqual({ asked: [], missing: [] });
    });

    it('reads an empty cache as missing either way', () => {
      expect(verdict(false)).toBe(false);
      expect(verdict(true)).toBe(false);
    });

    it('avoids importing playwright-core on eligible Linux when headless chromium, headed chromium, or firefox is installed', () => {
      lay('shell', 'full', 'firefox');

      expect(runHookProbe('chromium', false)).toEqual({
        installed: true,
        loadedPlaywright: !fastPathSupported,
        asked: [path.join(cache, `chromium_headless_shell-${revision}`, shellRelative)],
      });
      expect(runHookProbe('chromium', true)).toEqual({
        installed: true,
        loadedPlaywright: !fastPathSupported,
        asked: [path.join(cache, `chromium-${revision}`, fullRelative)],
      });
      expect(runHookProbe('firefox', false)).toEqual({
        installed: true,
        loadedPlaywright: !fastPathSupported,
        asked: [path.join(cache, firefoxRelative)],
      });
    });

    it('falls back to playwright-core on cache misses, full-only headless cache, or missing shell completion marker', () => {
      expect(runHookProbe('chromium', false)).toEqual({ installed: false, loadedPlaywright: true, asked: [] });
      expect(runHookProbe('chromium', true)).toEqual({ installed: false, loadedPlaywright: true, asked: [] });

      lay('full');
      expect(runHookProbe('chromium', false)).toEqual({ installed: false, loadedPlaywright: true, asked: [] });

      const unmarkedShell = path.join(cache, `chromium_headless_shell-${revision}`, shellRelative);
      mkdirSync(path.dirname(unmarkedShell), { recursive: true });
      writeFileSync(unmarkedShell, '');
      expect(runHookProbe('chromium', false)).toEqual({ installed: false, loadedPlaywright: true, asked: [] });
    });

    it('falls back to playwright-core on host platform override and for webkit with revisionOverrides', () => {
      lay('shell', 'full', 'webkit');
      // Target an architecture that differs from this host so headed Chromium also proves
      // the fast path does not mistakenly return the host-arch binary under an override.
      const otherLinuxHost = process.arch === 'arm64' ? 'ubuntu24.04-x64' : 'ubuntu24.04-arm64';

      expect(
        runHookProbe('chromium', false, {
          env: isolatedEnv({ PLAYWRIGHT_BROWSERS_PATH: cache, PLAYWRIGHT_HOST_PLATFORM_OVERRIDE: 'ubuntu24.04-x64' }),
        }),
      ).toEqual({
        installed: true,
        loadedPlaywright: true,
        asked: [path.join(cache, `chromium_headless_shell-${revision}`, shellRelative)],
      });

      expect(
        runHookProbe('chromium', true, {
          env: isolatedEnv({ PLAYWRIGHT_BROWSERS_PATH: cache, PLAYWRIGHT_HOST_PLATFORM_OVERRIDE: otherLinuxHost }),
        }),
      ).toEqual({
        installed: false,
        loadedPlaywright: true,
        asked: [],
      });

      expect(runHookProbe('webkit', false)).toEqual({
        installed: true,
        loadedPlaywright: true,
        asked: [path.join(cache, webkitRelative)],
      });
    });

    it.runIf(fastPathSupported)(
      "resolves PLAYWRIGHT_BROWSERS_PATH='0' via a temporary package root without modifying installed dependencies",
      () => {
        const tempPackageRoot = path.join(cache, 'playwright-core');
        mkdirSync(tempPackageRoot, { recursive: true });
        writeFileSync(path.join(tempPackageRoot, 'package.json'), '{"name":"playwright-core"}\n');
        copyFileSync(path.join(packageDir, 'browsers.json'), path.join(tempPackageRoot, 'browsers.json'));
        const localBrowsers = path.join(tempPackageRoot, '.local-browsers');
        layIn(localBrowsers, 'shell');

        expect(
          runHookProbe('chromium', false, {
            env: isolatedEnv({ PLAYWRIGHT_BROWSERS_PATH: '0' }),
            playwrightPackageJsonUrl: pathToFileURL(path.join(tempPackageRoot, 'package.json')).href,
          }),
        ).toEqual({
          installed: true,
          loadedPlaywright: false,
          asked: [path.join(localBrowsers, `chromium_headless_shell-${revision}`, shellRelative)],
        });
      },
    );

    it('matches Playwright cache-path resolution across relative paths, INIT_CWD, and npm_config aliases', () => {
      const relative = path.join('nested', 'browsers');
      const nestedCache = path.join(cache, relative);
      layIn(nestedCache, 'shell');
      const expectedNested = path.join(nestedCache, `chromium_headless_shell-${revision}`, shellRelative);

      expect(
        runHookProbe('chromium', false, {
          cwd: cache,
          env: isolatedEnv({ PLAYWRIGHT_BROWSERS_PATH: relative }),
        }),
      ).toEqual({
        installed: true,
        loadedPlaywright: !fastPathSupported,
        asked: [expectedNested],
      });

      for (const initCwdKey of ['INIT_CWD', 'npm_config_init_cwd', 'npm_package_config_init_cwd'] as const) {
        expect(
          runHookProbe('chromium', false, {
            cwd: tmpdir(),
            env: isolatedEnv({ PLAYWRIGHT_BROWSERS_PATH: relative, [initCwdKey]: cache }),
          }),
        ).toEqual({
          installed: true,
          loadedPlaywright: !fastPathSupported,
          asked: [expectedNested],
        });
      }

      lay('shell');
      const expectedAbsolute = path.join(cache, `chromium_headless_shell-${revision}`, shellRelative);
      for (const pathKey of ['npm_config_playwright_browsers_path', 'npm_package_config_playwright_browsers_path'] as const) {
        expect(runHookProbe('chromium', false, { env: isolatedEnv({ [pathKey]: cache }) })).toEqual({
          installed: true,
          loadedPlaywright: !fastPathSupported,
          asked: [expectedAbsolute],
        });
      }
    });

    it.runIf(process.platform === 'linux' || process.platform === 'darwin' || process.platform === 'win32')(
      'resolves the OS default cache directory with Playwright parity',
      () => {
        const base = path.join(cache, 'os-default');
        const defaultBrowsers =
          process.platform === 'darwin'
            ? path.join(base, 'Library', 'Caches', 'ms-playwright')
            : path.join(base, 'ms-playwright');
        const envKey = process.platform === 'win32' ? 'LOCALAPPDATA' : process.platform === 'darwin' ? 'HOME' : 'XDG_CACHE_HOME';
        layIn(defaultBrowsers, 'shell');

        expect(runHookProbe('chromium', false, { env: isolatedEnv({ [envKey]: base }) })).toEqual({
          installed: true,
          loadedPlaywright: !fastPathSupported,
          asked: [path.join(defaultBrowsers, `chromium_headless_shell-${revision}`, shellRelative)],
        });
      },
    );

    it('defers without logs and returns no doctor verdict when env cache disagrees with process.env across all spellings', async () => {
      // Populate `cache` so a broken mismatch guard would report installed via the fast path.
      lay('shell');
      for (const key of [
        'PLAYWRIGHT_BROWSERS_PATH',
        'npm_config_playwright_browsers_path',
        'npm_package_config_playwright_browsers_path',
      ] as const) {
        const env = isolatedEnv({ [key]: cache });
        expect(await browserCheck('chromium', env, false)).toEqual([]);

        const installed: BrowserName[][] = [];
        const logs: string[] = [];
        let installerEnv: NodeJS.ProcessEnv | undefined;
        await ensureBrowsersInstalled(['chromium'], {
          log: (line) => logs.push(line),
          env,
          install: async (names, context) => {
            installed.push([...names]);
            installerEnv = context.env;
          },
        });
        expect(installed).toEqual([['chromium']]);
        expect(logs).toEqual([]);
        expect(installerEnv?.[key]).toBe(cache);
      }
    });

    it.runIf(process.platform === 'linux')(
      'defers when equal relative PLAYWRIGHT_BROWSERS_PATH values resolve differently through INIT_CWD or its aliases',
      () => {
        const processBase = path.join(cache, 'process-root');
        const envBase = path.join(cache, 'env-root');
        const cwdBase = path.join(cache, 'cwd-root');
        const relative = 'browsers';
        // Populate every candidate root so a raw-string-only guard would falsely claim installed.
        layIn(path.join(processBase, relative), 'shell');
        layIn(path.join(envBase, relative), 'shell');
        layIn(path.join(cwdBase, relative), 'shell');

        const expectedDeferred: MismatchProbeResult = {
          checks: [],
          installed: [['chromium']],
          logs: [],
          asked: [],
          loadedPlaywright: false,
        };
        const processEnv = isolatedEnv({ PLAYWRIGHT_BROWSERS_PATH: relative, INIT_CWD: processBase });

        for (const initCwdKey of ['INIT_CWD', 'npm_config_init_cwd', 'npm_package_config_init_cwd'] as const) {
          const callEnv = isolatedEnv({ PLAYWRIGHT_BROWSERS_PATH: relative, [initCwdKey]: envBase });
          expect(runMismatchProbe(processEnv, callEnv, cwdBase)).toEqual(expectedDeferred);
        }

        // Unset `INIT_CWD` resolves against `cwdBase`, which disagrees with `processBase`.
        expect(runMismatchProbe(processEnv, isolatedEnv({ PLAYWRIGHT_BROWSERS_PATH: relative }), cwdBase)).toEqual(expectedDeferred);

        // Aliased `process.env` vs aliased `env` also compares the fully resolved roots.
        expect(
          runMismatchProbe(
            isolatedEnv({ PLAYWRIGHT_BROWSERS_PATH: relative, npm_config_init_cwd: processBase }),
            isolatedEnv({ PLAYWRIGHT_BROWSERS_PATH: relative, npm_package_config_init_cwd: envBase }),
            cwdBase,
          ),
        ).toEqual(expectedDeferred);
      },
    );

    it.runIf(process.platform === 'linux')(
      'defers when default Linux browser caches disagree through XDG_CACHE_HOME',
      () => {
        const processXdg = path.join(cache, 'process-xdg');
        const envXdg = path.join(cache, 'env-xdg');
        layIn(path.join(processXdg, 'ms-playwright'), 'shell');
        layIn(path.join(envXdg, 'ms-playwright'), 'shell');

        const expectedDeferred: MismatchProbeResult = {
          checks: [],
          installed: [['chromium']],
          logs: [],
          asked: [],
          loadedPlaywright: false,
        };

        expect(
          runMismatchProbe(isolatedEnv({ XDG_CACHE_HOME: processXdg }), isolatedEnv({ XDG_CACHE_HOME: envXdg })),
        ).toEqual(expectedDeferred);
        expect(
          runMismatchProbe(isolatedEnv({ XDG_CACHE_HOME: processXdg }), isolatedEnv({ XDG_CACHE_HOME: undefined })),
        ).toEqual(expectedDeferred);
        expect(
          runMismatchProbe(isolatedEnv({ XDG_CACHE_HOME: undefined }), isolatedEnv({ XDG_CACHE_HOME: envXdg })),
        ).toEqual(expectedDeferred);
      },
    );

    const hostShellRoot = path.join(hostBrowsersPath, `chromium_headless_shell-${revision}`);
    const hostShellExe = path.join(hostShellRoot, shellRelative);
    const hasHostOverride = Boolean(
      process.env['PLAYWRIGHT_HOST_PLATFORM_OVERRIDE'] ||
        process.env['npm_config_playwright_host_platform_override'] ||
        process.env['npm_package_config_playwright_host_platform_override'],
    );
    const hostBuilds: Array<{ readonly browser: BrowserName; readonly headed: boolean; readonly expected: string }> = [
      ...(existsSync(path.join(hostShellRoot, 'INSTALLATION_COMPLETE')) && existsSync(hostShellExe)
        ? [{ browser: 'chromium' as const, headed: false, expected: hostShellExe }]
        : []),
      ...(existsSync(reported) ? [{ browser: 'chromium' as const, headed: true, expected: reported }] : []),
      ...(existsSync(firefoxReported) ? [{ browser: 'firefox' as const, headed: false, expected: firefoxReported }] : []),
    ];

    it.runIf(!hasHostOverride && hostBuilds.length > 0)(
      'agrees with playwright-core on installed host builds',
      () => {
        for (const { browser, headed, expected } of hostBuilds) {
          const result = runHookProbe(browser, headed, { cwd: process.cwd(), env: { ...process.env } });
          expect(result.installed).toBe(true);
          expect(result.loadedPlaywright).toBe(!fastPathSupported);
          expect(result.asked[0]).toBe(expected);
        }
      },
    );
  });
});
