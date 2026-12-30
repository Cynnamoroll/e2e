import { execFile } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { promisify } from 'node:util';
import type { ensureDaemon, StopDaemonOptions } from 'agent-device';
import type { DeviceClientConfig } from '@e2e-dev/mobile';
import { raceAbort } from 'e2e/engine';
import { leaseSession } from './session.ts';

const exec = promisify(execFile);

export type AgentDeviceHost = NonNullable<StopDaemonOptions['host']>;

type LimrunDaemon = Awaited<ReturnType<typeof ensureDaemon>>;

export interface StartedDaemon {
  readonly startup: Promise<LimrunDaemon>;
  readonly host: AgentDeviceHost;
  daemon?: LimrunDaemon;
}

function installedVersion(): string {
  let directory = path.dirname(fileURLToPath(import.meta.resolve('agent-device')));
  while (true) {
    const file = path.join(directory, 'package.json');
    let manifest: unknown;
    try {
      manifest = JSON.parse(readFileSync(file, 'utf8'));
    } catch { }
    if (isRecord(manifest) && manifest['name'] === 'agent-device') {
      const version = manifest['version'];
      if (typeof version !== 'string') throw new Error(`Cannot find the installed agent-device version: ${file} declares none`);
      return version;
    }
    const parent = path.dirname(directory);
    if (parent === directory) throw new Error('Cannot find the installed agent-device package');
    directory = parent;
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function assertDriverVersion(expected: string): void {
  const actual = installedVersion();
  if (actual !== expected) throw new Error(`@e2e-dev/limrun uses agent-device ${actual}, but @e2e-dev/mobile uses ${expected}. Install matching versions.`);
}

export async function assertAndroidTools(env: NodeJS.ProcessEnv, signal: AbortSignal): Promise<void> {
  try {
    await exec('adb', ['version'], { env, signal });
  } catch (cause) {
    if (signal.aborted) throw signal.reason;
    throw new Error('Limrun Android requires the Android SDK Platform-Tools adb executable on PATH. The device still runs in Limrun.', { cause });
  }
}

export interface LeaseBinding {
  client: DeviceClientConfig;
  deviceId: string;
  installedApp?: string;
}

interface AttachRequest {
  runId: string;
  slot: number;
  platform: 'ios' | 'android';
  app?: string | undefined;
  appPath?: string | undefined;
}

export async function attach({ stateDir }: LimrunDaemon, host: AgentDeviceHost, request: AttachRequest, signal: AbortSignal): Promise<LeaseBinding> {
  const { createAgentDeviceClient } = await import('agent-device');
  const { runId, slot, platform, app, appPath } = request;
  const session = leaseSession(stateDir);
  const lease = await createAgentDeviceClient({ stateDir, session }, { host }).leases.allocate({
    tenant: 'e2e', runId, clientId: `worker-${slot}`, leaseBackend: `${platform}-instance`, leaseProvider: 'limrun', retainOnClose: true, signal,
  });
  if (!lease.retainOnClose) throw new Error('agent-device did not retain the Limrun lease across session close');
  const client: DeviceClientConfig = {
    stateDir, tenant: lease.tenantId, runId: lease.runId, leaseId: lease.leaseId,
    leaseBackend: lease.backend, leaseProvider: 'limrun',
    ...(lease.deviceKey === undefined ? {} : { deviceKey: lease.deviceKey }),
    ...(lease.clientId === undefined ? {} : { clientId: lease.clientId }),
  };
  const binding: LeaseBinding = { client, deviceId: `limrun:${platform}:${lease.leaseId}` };
  if (appPath !== undefined) {
    const device = createAgentDeviceClient({ ...client, session }, { host });
    const installed = await device.apps.install({ appPath, ...(platform === 'ios' ? { udid: binding.deviceId } : { serial: binding.deviceId }), ...(app === undefined ? {} : { app }), platform, signal });
    const id = installed.appId ?? installed.bundleId ?? installed.package ?? app;
    if (!id) throw new Error('Limrun installed the build but agent-device returned no app identifier');
    binding.installedApp = id;
  }
  return binding;
}

export async function stopStartedDaemon(stateDir: string, started: StartedDaemon, signal: AbortSignal): Promise<void> {
  const { startup, host } = started;
  let daemon = started.daemon;
  if (daemon === undefined) {
    try {
      daemon = await raceAbort(startup, signal, 'waiting for the Limrun daemon to start');
    } catch (cause) {
      if (signal.aborted) {
        void startup.then(
          (late) => import('agent-device').then(({ stopDaemon }) => stopDaemon(late, { clean: true, host, signal: AbortSignal.timeout(10_000) })).catch(() => {}),
          () => stopAfterFailedStart(stateDir, host, AbortSignal.timeout(10_000)).catch(() => {}),
        );
        throw new Error(`Could not stop the Limrun daemon: ${messageOf(cause)}. Retained state at ${stateDir}`, { cause });
      }
      await stopAfterFailedStart(stateDir, host, signal);
      return;
    }
  }
  try {
    const { stopDaemon } = await import('agent-device');
    await stopDaemon(daemon, { clean: true, host, signal });
  } catch (cause) {
    throw new Error(`Could not stop the Limrun daemon: ${messageOf(cause)}. Retained state at ${stateDir}`, { cause });
  }
}

async function stopAfterFailedStart(stateDir: string, host: AgentDeviceHost, signal: AbortSignal): Promise<void> {
  const file = path.join(stateDir, 'daemon.json');
  try {
    const contents = await readRegistration(file);
    if (contents === undefined) return;
    const daemon = daemonIdentity(JSON.parse(contents));
    if (daemon === undefined) throw new Error('Missing daemon identity');
    const { stopDaemon } = await import('agent-device');
    const report = await stopDaemon({ stateDir, daemon, started: true }, { clean: true, host, signal });
    if (!report.stopped && await readRegistration(file) !== undefined) throw new Error('A daemon is still registered');
  } catch (cause) {
    throw new Error(`Could not confirm daemon exit: ${messageOf(cause)}. Retained state at ${stateDir}`, { cause });
  }
}

function daemonIdentity(record: unknown): { pid: number; processStartTime: string } | undefined {
  const { pid, processStartTime } = isRecord(record) ? record : {};
  if (typeof pid !== 'number' || typeof processStartTime !== 'string') return undefined;
  return Number.isSafeInteger(pid) && pid > 0 && processStartTime.trim() !== '' ? { pid, processStartTime } : undefined;
}

async function readRegistration(file: string): Promise<string | undefined> {
  try {
    return await readFile(file, 'utf8');
  } catch (cause) {
    if (isRecord(cause) && cause['code'] === 'ENOENT') return undefined;
    throw cause;
  }
}

export function messageOf(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}
