import { fork, type ChildProcess } from 'node:child_process';
import { existsSync } from 'node:fs';
import { totalmem } from 'node:os';
import { fileURLToPath } from 'node:url';
import { isDeepStrictEqual } from 'node:util';
import { WARNED_TSCONFIGS_ENV, warnedTsconfigs } from '../../config/tsconfig.ts';
import { InfrastructureError } from '@e2e-dev/core/lib/internal/errors';
import { onBun } from '../../internal/runtime.ts';
import type { HostReservation, ReserveHost } from '@e2e-dev/core/lib/run/reservations';
import { NO_SERVICES, type ServiceView } from '../services.ts';
import type { SpawnUnitRunner, UnitRunner, UnitRunnerEvents } from '../unit-runner.ts';
import type {
  ChildProcessInbound,
  ChildProcessOutbound,
  MainToWorker,
  WorkerBootstrap,
} from './protocol.ts';

function resolveEntry(): { path: string; execArgv: string[] } {
  const js = fileURLToPath(new URL('./entry.js', import.meta.url));
  if (existsSync(js)) return { path: js, execArgv: [] };
  const ts = fileURLToPath(new URL('./entry.ts', import.meta.url));
  if (existsSync(ts)) {
    return { path: ts, execArgv: ['--import', new URL('../../config/register.ts', import.meta.url).href] };
  }
  throw new InfrastructureError('WORKER_ENTRY_MISSING', 'e2e worker entry module not found');
}

function workerExecArgv(env: NodeJS.ProcessEnv, loader: string[]): string[] {
  if (onBun || /--max[-_](?:semi[-_]space|heap)[-_]size/.test(env.NODE_OPTIONS ?? '')) return loader;
  const memory = Math.min(totalmem(), process.constrainedMemory() || Infinity);
  return memory <= 1024 ** 3 ? loader : ['--max-semi-space-size=8', ...loader];
}

function workerEnv(env: NodeJS.ProcessEnv): NodeJS.ProcessEnv {
  return { ...env, [WARNED_TSCONFIGS_ENV]: warnedTsconfigs() };
}

function forkWorker(projectRoot: string, env: NodeJS.ProcessEnv): ChildProcess {
  const entry = resolveEntry();
  const child = fork(entry.path, [], {
    cwd: projectRoot,
    execArgv: workerExecArgv(env, entry.execArgv),
    stdio: ['ignore', 'inherit', 'inherit', 'ipc'],
    env,
  });
  child.on('error', () => undefined);
  return child;
}

export class StandbyWorker {
  private readonly closed: Promise<void>;
  private state: 'waiting' | 'adopted' | 'discarded' = 'waiting';

  static start(projectRoot: string, env: NodeJS.ProcessEnv): StandbyWorker | undefined {
    if (onBun || env.NODE_OPTIONS || env.NODE_DEBUG || env.NODE_DEBUG_NATIVE) return undefined;
    const forked = workerEnv(env);
    try {
      return new StandbyWorker(forkWorker(projectRoot, forked), forked);
    } catch {
      return undefined;
    }
  }

  private constructor(private readonly child: ChildProcess, private readonly env: NodeJS.ProcessEnv) {
    this.closed = new Promise((resolve) => child.once('close', () => resolve()));
    child.unref();
    child.channel?.unref();
  }

  adopt(env: NodeJS.ProcessEnv): ChildProcess | undefined {
    if (this.state !== 'waiting') return undefined;
    const { child } = this;
    const running = child.pid !== undefined && child.connected && child.exitCode === null && child.signalCode === null;
    if (running && isDeepStrictEqual(env, this.env)) {
      this.state = 'adopted';
      this.ref();
      return child;
    }
    void this.discard();
    return undefined;
  }

  async discard(): Promise<void> {
    if (this.state === 'adopted') return;
    this.state = 'discarded';
    this.ref();
    this.child.kill('SIGKILL');
    await this.closed;
  }

  private ref(): void {
    this.child.ref();
    this.child.channel?.ref();
  }
}

export type ChildProcessSpawnOptions = Omit<WorkerBootstrap, 'targetName' | 'workerSlot' | 'resource' | 'services'> & {
  readonly env: NodeJS.ProcessEnv;
  readonly resourceFor: (targetName: string, workerSlot: number) => WorkerBootstrap['resource'];
  readonly reserveHost: ReserveHost;
  readonly targetViews: ReadonlyMap<string, ServiceView>;
  readonly standby?: StandbyWorker | undefined;
};

export function childProcessSpawner(options: ChildProcessSpawnOptions): SpawnUnitRunner {
  const { env, resourceFor, targetViews, reserveHost, standby, ...bootstrap } = options;
  const services = Object.fromEntries([...targetViews].map(([name, view]) => [name, view.wire]));
  return (targetName, workerSlot, events) => new ChildProcessRunner(
    { ...bootstrap, targetName, workerSlot, services, resource: resourceFor(targetName, workerSlot) },
    { projectRoot: bootstrap.projectRoot, env, targetViews, reserveHost, standby },
    events,
  );
}

class ChildProcessRunner implements UnitRunner {
  readonly exit: Promise<void>;
  private readonly child: ChildProcess;
  private exited = false;

  constructor(
    bootstrap: WorkerBootstrap,
    spawn: Pick<ChildProcessSpawnOptions, 'projectRoot' | 'env' | 'reserveHost' | 'targetViews' | 'standby'>,
    events: UnitRunnerEvents,
  ) {
    const env = workerEnv(spawn.env);
    this.child = spawn.standby?.adopt(env) ?? forkWorker(spawn.projectRoot, env);
    const hosts = new Map<number, HostReservation>();
    this.child.on('message', (message) => {
      const outbound = message as ChildProcessOutbound;

      if (outbound.type === 'reserve-host') {
        const { id, engine, target } = outbound;
        const host = spawn.reserveHost(engine, target);
        hosts.set(id, host);
        void host.ready.then((held) => {
          if (hosts.has(id)) this.post({ type: 'host-ready', id, held });
        });
        return;
      }
      if (outbound.type === 'commit-host') {
        hosts.get(outbound.id)?.commit(outbound.allocation);
        return;
      }
      if (outbound.type === 'release-host') {
        hosts.get(outbound.id)?.release();
        hosts.delete(outbound.id);
        return;
      }
      if (outbound.type !== 'service-call') {
        events.onMessage(outbound);

        return;
      }

      const view = spawn.targetViews.get(outbound.target) ?? NO_SERVICES;
      void view.call(outbound.call, outbound.args)
        .then((reply) => this.post({ type: 'service-reply', requestId: outbound.requestId, reply }));
    });
    this.exit = new Promise<void>((resolve) => {
      this.child.once('close', (code, signal) => {
        this.exited = true;
        for (const host of hosts.values()) host.release();
        hosts.clear();
        events.onExit(`code ${String(code)}, signal ${String(signal)}`, signal);
        resolve();
      });
    });
    this.post({ type: 'bootstrap', bootstrap });
  }

  get alive(): boolean {
    return !this.exited;
  }

  send(message: MainToWorker): void {
    this.post(message);
  }

  private post(message: ChildProcessInbound): void {
    if (this.exited || !this.child.connected) return;
    try {
      this.child.send(message);
    } catch {
    }
  }

  kill(): void {
    if (!this.exited) this.child.kill('SIGKILL');
  }
}
