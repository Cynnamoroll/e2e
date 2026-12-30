import type { Detection, Framework, FrameworkManifest, ProductionScripts } from '../frameworks.ts';
import { commandsOf, declares, DEV_SCRIPT, fixedPort } from './scripts.ts';

const NAME = 'Next.js';
const DOCS = '/frameworks/nextjs';
const DEFAULT_PORT = 3000;
const BUILD_SCRIPT = 'build';
const START_SCRIPT = 'start';
const PORT_FLAGS = new Set(['--port', '-p']);
const CONCURRENTLY_ARGS = /(?<=(?:^|\s)concurrently\s).*/u;
const QUOTED_ARG = /((?:-n|--names)[\s=]+)?("[^"]*"|'[^']*')/gu;

export const nextjs: Framework = {
  claims: (manifest) => declares(manifest, 'next'),

  detect({ manifest }): Detection {
    const scripts = manifest.scripts ?? {};
    const dev = scripts[DEV_SCRIPT];
    if (dev === undefined) {
      return { kind: 'unsupported', framework: NAME, docs: DOCS, reason: `package.json has no ${DEV_SCRIPT} script` };
    }
    const port = scriptPort(dev);
    if (port === undefined) {
      return { kind: 'unsupported', framework: NAME, docs: DOCS, reason: `init cannot read a fixed port from the ${DEV_SCRIPT} script` };
    }
    const start = scripts[START_SCRIPT];
    const production = scripts[BUILD_SCRIPT] !== undefined && start !== undefined && scriptPort(start) === port;
    return {
      kind: 'app',
      framework: NAME,
      docs: DOCS,
      url: `http://localhost:${port}`,
      dev: DEV_SCRIPT,
      ...(production ? { production: { build: BUILD_SCRIPT, start: START_SCRIPT } } : {}),
    };
  },

  productionScripts(manifest: FrameworkManifest): ProductionScripts | undefined {
    const scripts = manifest.scripts ?? {};
    return scripts[BUILD_SCRIPT] === undefined || scripts[START_SCRIPT] === undefined ? undefined : { build: BUILD_SCRIPT, start: START_SCRIPT };
  },
};

function portSetting(tokens: readonly string[]): string | undefined {
  let variable: string | undefined;
  for (const [index, token] of tokens.entries()) {
    const flag = PORT_FLAGS.has(token)
      ? tokens[index + 1] ?? ''
      : /^--port=(.*)$/u.exec(token)?.[1] ?? /^-p(\d.*)$/u.exec(token)?.[1];
    if (flag !== undefined) return flag;
    variable ??= /^PORT=(.*)$/u.exec(token)?.[1];
  }
  return variable;
}

function runsNext(script: string): boolean {
  return commandsOf(script).some((command) => command.includes('next'));
}

function withoutSiblings(script: string): string {
  return script.replace(CONCURRENTLY_ARGS, (args) => {
    let found = false;
    const kept = args.replace(QUOTED_ARG, (text, names: string | undefined, command: string) => {
      const next = names === undefined && runsNext(command);
      found ||= next;
      return next ? text : '';
    });
    return found ? kept : args;
  });
}

function scriptPort(script: string): number | undefined {
  const commands = commandsOf(withoutSiblings(script));
  const server = commands.findIndex((command) => command.includes('next'));
  if (server !== -1 && commands.some((command, index) => index !== server && portSetting(command) !== undefined)) return undefined;
  const value = portSetting(server === -1 ? commands.flat() : commands[server] ?? []);
  return value === undefined ? DEFAULT_PORT : fixedPort(value);
}
