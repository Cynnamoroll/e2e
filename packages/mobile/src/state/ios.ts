import { existsSync } from 'node:fs';
import path from 'node:path';
import { EngineError, type EngineStorageData } from '@e2e-dev/core/engine';
import { cancelled, invalidState, unsupported } from '../support.ts';
import {
  isValidGroupId,
  isValidSqliteDatabase,
  MAX_STATE_UNCOMPRESSED_BYTES,
  packMobileStateBlob,
  type SnapshotFile,
  type SnapshotLimits,
} from './codec.ts';
import { packDirectory, unpackDirectory, validateTarBuffer } from './archive.ts';
import { captureIosKeychain, resetIosKeychain, restoreIosKeychain, simulatorKeychainPath } from './ios-keychain.ts';
import {
  clearIosContainerPreferences,
  exportIosContainerPreferences,
  importIosContainerPreferences,
  validatePlistMap,
} from './ios-prefs.ts';
import {
  commandFailure,
  defaultStateCommandRunner,
  installBeforeRestoreHint,
  type CommandExecOptions,
  type MobileStateContext,
  type StateCommandRunner,
} from './runner.ts';

export interface IosAppStateData {
  readonly platform: 'ios';
  readonly appId: string;
  readonly containerTar: Buffer;
  readonly preferences: ReadonlyMap<string, Buffer>;
  readonly appGroups: ReadonlyMap<string, Buffer>;
  readonly appGroupPreferences: ReadonlyMap<string, ReadonlyMap<string, Buffer>>;
  readonly keychainDb?: Buffer | undefined;
}

const IOS_DATA_EXCLUDES: ReadonlySet<string> = new Set([
  '.com.apple.mobile_container_manager.metadata.plist',
  'SystemData',
  'tmp',
  'Library/Caches',
  'Library/Preferences',
]);
const IOS_DATA_PRESERVE: ReadonlySet<string> = new Set([
  '.com.apple.mobile_container_manager.metadata.plist',
  'SystemData',
]);
const IOS_DATA_PROTECTED: ReadonlySet<string> = new Set([
  ...IOS_DATA_PRESERVE,
  'Library/Preferences',
]);
const IOS_DATA_CLEAR_DIRS: readonly string[] = ['tmp'];
const IOS_DATA_ENSURE_DIRS: readonly string[] = ['Documents', 'Library', 'Library/Preferences', 'Library/Caches', 'tmp'];

const IOS_GROUP_EXCLUDES: ReadonlySet<string> = new Set([
  '.com.apple.mobile_container_manager.metadata.plist',
  'tmp',
  'Library/Caches',
  'Library/Preferences',
]);
const IOS_GROUP_PRESERVE: ReadonlySet<string> = new Set([
  '.com.apple.mobile_container_manager.metadata.plist',
]);
const IOS_GROUP_PROTECTED: ReadonlySet<string> = new Set([
  ...IOS_GROUP_PRESERVE,
  'Library/Preferences',
]);
const IOS_GROUP_CLEAR_DIRS: readonly string[] = ['tmp'];

function assertIosSimulator(context: MobileStateContext, runner: StateCommandRunner): void {
  if (runner.hostPlatform !== 'darwin') {
    throw unsupported('mobile session state on iOS requires a local iOS simulator on macOS');
  }
  if (context.deviceKind === 'device') {
    throw unsupported('mobile session state on iOS is supported on local simulators only, not physical devices');
  }
}

export async function captureIosState(
  context: MobileStateContext,
  runner: StateCommandRunner,
  signal: AbortSignal,
  limits?: SnapshotLimits,
): Promise<EngineStorageData> {
  assertIosSimulator(context, runner);
  const execOpts: CommandExecOptions = { env: context.env, signal };
  const maxUncompressed = limits?.maxUncompressedBytes ?? MAX_STATE_UNCOMPRESSED_BYTES;
  let remainingUncompressed = maxUncompressed;
  const consumeUncompressed = (bytes: number): void => {
    remainingUncompressed -= bytes;
    if (remainingUncompressed < 0) {
      throw new EngineError('ENGINE_FAILURE', 'iOS session state exceeds the session state limit', {
        retryable: false,
      });
    }
  };
  const dataDir = await resolveIosDataContainer(context.deviceId, context.appId, runner, execOpts, false);
  context.onMutate?.();
  const groups = await resolveIosAppGroups(context.deviceId, context.appId, runner, execOpts);

  const snapshotSqlite = async (filePath: string, remainingBytes: number): Promise<Buffer | undefined> => {
    const backup = await runner.backupSqlite(filePath, { ...execOpts, maxBytes: Math.max(0, remainingBytes) });
    if (backup === undefined && existsSync(filePath)) {
      throw new EngineError('ENGINE_FAILURE', `could not back up SQLite database "${path.basename(filePath)}"`, {
        retryable: false,
      });
    }
    return backup;
  };

  const containerTar = await packDirectory(dataDir, {
    exclude: IOS_DATA_EXCLUDES,
    snapshotSqlite,
    maxUncompressedBytes: remainingUncompressed,
    onUncompressedBytes: consumeUncompressed,
  });

  const preferences = await exportIosContainerPreferences(
    context.deviceId,
    dataDir,
    `${context.appId}.plist`,
    runner,
    execOpts,
    {
      maxUncompressedBytes: remainingUncompressed,
      onUncompressedBytes: consumeUncompressed,
    },
  );

  const files: SnapshotFile[] = [{ path: 'container.tar', data: containerTar }];
  for (const [name, plist] of preferences) {
    files.push({ path: `preferences/${name}`, data: plist });
  }

  for (const [groupId, groupDir] of groups) {
    if (!existsSync(groupDir)) continue;
    const groupTar = await packDirectory(groupDir, {
      exclude: IOS_GROUP_EXCLUDES,
      snapshotSqlite,
      maxUncompressedBytes: remainingUncompressed,
      onUncompressedBytes: consumeUncompressed,
    });
    files.push({ path: `app-groups/${groupId}/container.tar`, data: groupTar });
    const groupPrefs = await exportIosContainerPreferences(
      context.deviceId,
      groupDir,
      `${groupId}.plist`,
      runner,
      execOpts,
      {
        maxUncompressedBytes: remainingUncompressed,
        onUncompressedBytes: consumeUncompressed,
      },
    );
    for (const [name, plist] of groupPrefs) {
      files.push({ path: `app-groups/${groupId}/preferences/${name}`, data: plist });
    }
  }

  const keychainDb = await captureIosKeychain(context.deviceId, dataDir, runner, execOpts, {
    maxUncompressedBytes: remainingUncompressed,
    onUncompressedBytes: consumeUncompressed,
  });
  if (keychainDb !== undefined) {
    files.push({ path: 'keychain.db', data: keychainDb });
  }

  return packMobileStateBlob({ platform: 'ios', appId: context.appId }, files, limits);
}

export async function restoreIosState(
  data: IosAppStateData,
  context: MobileStateContext,
  runner: StateCommandRunner,
  signal: AbortSignal,
  limits?: SnapshotLimits,
): Promise<void> {
  assertIosSimulator(context, runner);
  const execOpts: CommandExecOptions = { env: context.env, signal };
  const maxUncompressed = limits?.maxUncompressedBytes ?? MAX_STATE_UNCOMPRESSED_BYTES;

  let remainingUncompressed = maxUncompressed;
  const consumeRestore = (bytes: number): void => {
    remainingUncompressed -= bytes;
    if (remainingUncompressed < 0) {
      throw invalidState('iOS session state exceeds the session state limit');
    }
  };
  await validateTarBuffer(data.containerTar, {
    protectedPaths: IOS_DATA_PROTECTED,
    requireDirs: new Set(IOS_DATA_ENSURE_DIRS),
    maxUncompressedBytes: remainingUncompressed,
  });
  consumeRestore(data.containerTar.length);
  for (const buf of data.preferences.values()) consumeRestore(buf.length);
  for (const groupTar of data.appGroups.values()) {
    await validateTarBuffer(groupTar, {
      protectedPaths: IOS_GROUP_PROTECTED,
      requireDirs: new Set(['Library', ...IOS_GROUP_CLEAR_DIRS]),
      maxUncompressedBytes: remainingUncompressed,
    });
    consumeRestore(groupTar.length);
  }
  for (const prefsMap of data.appGroupPreferences.values()) {
    for (const buf of prefsMap.values()) consumeRestore(buf.length);
  }
  if (data.keychainDb !== undefined) {
    consumeRestore(data.keychainDb.length);
    if (!isValidSqliteDatabase(data.keychainDb)) {
      throw invalidState('iOS simulator keychain snapshot is not a valid SQLite database');
    }
  }

  await validatePlistMap(data.preferences, 'iOS preferences', runner, execOpts);
  for (const [groupId, prefs] of data.appGroupPreferences) {
    await validatePlistMap(prefs, `iOS App Group preferences (${groupId})`, runner, execOpts);
  }

  const dataDir = await resolveIosDataContainer(context.deviceId, context.appId, runner, execOpts, context.hasAppPath);
  const destGroups = await resolveIosAppGroups(context.deviceId, context.appId, runner, execOpts);

  for (const groupId of new Set([...data.appGroups.keys(), ...data.appGroupPreferences.keys()])) {
    const destDir = destGroups.get(groupId);
    if (destDir === undefined || !existsSync(destDir)) {
      throw invalidState(
        `saved session includes App Group "${groupId}", which is not configured for "${context.appId}" on simulator ${context.deviceId}`,
      );
    }
  }

  if (signal.aborted) throw cancelled('restoring mobile session state cancelled');

  await terminateIosApp(context.deviceId, context.appId, runner, execOpts);
  context.onAppStopped?.(context.appId);
  if (signal.aborted) throw cancelled('restoring mobile session state cancelled');

  context.onMutate?.();
  await clearIosContainerPreferences(context.deviceId, dataDir, `${context.appId}.plist`, runner, execOpts);
  await unpackDirectory(dataDir, data.containerTar, {
    preserve: IOS_DATA_PRESERVE,
    clearDirs: IOS_DATA_CLEAR_DIRS,
    ensureDirs: IOS_DATA_ENSURE_DIRS,
  });
  await importIosContainerPreferences(context.deviceId, dataDir, data.preferences, runner, execOpts);

  for (const [groupId, groupDir] of destGroups) {
    if (!existsSync(groupDir)) continue;
    const preferences = data.appGroupPreferences.get(groupId);
    await clearIosContainerPreferences(context.deviceId, groupDir, `${groupId}.plist`, runner, execOpts);
    await unpackDirectory(groupDir, data.appGroups.get(groupId), {
      preserve: IOS_GROUP_PRESERVE,
      clearDirs: IOS_GROUP_CLEAR_DIRS,
    });
    if (preferences) await importIosContainerPreferences(context.deviceId, groupDir, preferences, runner, execOpts);
  }

  await restoreIosKeychain(context.deviceId, dataDir, data.keychainDb, runner, execOpts);
}

export async function clearIosState(
  context: MobileStateContext,
  runner: StateCommandRunner,
  signal: AbortSignal,
): Promise<void> {
  assertIosSimulator(context, runner);
  const execOpts: CommandExecOptions = { env: context.env, signal };
  let dataDir: string;
  try {
    dataDir = await resolveIosDataContainer(context.deviceId, context.appId, runner, execOpts, false);
  } catch (cause) {
    if (cause instanceof EngineError && cause.code === 'INVALID_STATE') {
      await resetIosKeychain(context.deviceId, runner, execOpts);
      throw new EngineError(
        'ENGINE_FAILURE',
        `cannot verify App Group cleanup for uninstalled app "${context.appId}" on simulator ${context.deviceId}; reinstall the same build before retrying cleanup`,
        { retryable: false, cause },
      );
    }
    throw cause;
  }

  const destGroups = await resolveIosAppGroups(context.deviceId, context.appId, runner, execOpts);
  await terminateIosApp(context.deviceId, context.appId, runner, execOpts);

  await clearIosContainerPreferences(context.deviceId, dataDir, `${context.appId}.plist`, runner, execOpts);
  await unpackDirectory(dataDir, undefined, {
    preserve: IOS_DATA_PRESERVE,
    clearDirs: IOS_DATA_CLEAR_DIRS,
    ensureDirs: IOS_DATA_ENSURE_DIRS,
  });

  await emptyAppGroups(context.deviceId, destGroups, runner, execOpts);

  if (existsSync(simulatorKeychainPath(dataDir, context.deviceId))) {
    await resetIosKeychain(context.deviceId, runner, execOpts);
  }
}

async function emptyAppGroups(
  udid: string,
  groups: ReadonlyMap<string, string>,
  runner: StateCommandRunner,
  options: CommandExecOptions,
): Promise<void> {
  for (const [groupId, groupDir] of groups) {
    if (!existsSync(groupDir)) continue;
    await clearIosContainerPreferences(udid, groupDir, `${groupId}.plist`, runner, options);
    await unpackDirectory(groupDir, undefined, {
      preserve: IOS_GROUP_PRESERVE,
      clearDirs: IOS_GROUP_CLEAR_DIRS,
    });
  }
}

const SIMULATOR_APP_CONTAINER = /^(.+)\/([^/]+)\/data\/Containers\/Data\/Application\/[^/]+$/;

export async function clearIosPreferencesAndAppGroups(
  cleared: Readonly<Record<string, unknown>>,
  options: CommandExecOptions,
  runner: StateCommandRunner = defaultStateCommandRunner,
): Promise<void> {
  const { bundleId, containerPath } = cleared;
  if (typeof bundleId !== 'string' || typeof containerPath !== 'string') return;
  const [, set, udid] = SIMULATOR_APP_CONTAINER.exec(containerPath) ?? [];
  if (set === undefined || udid === undefined || !existsSync(containerPath)) return;
  const inSet: StateCommandRunner = {
    ...runner,
    execText: (file, args, opts) => runner.execText(file, args[0] === 'simctl' ? ['simctl', '--set', set, ...args.slice(1)] : args, opts),
  };
  await clearIosContainerPreferences(udid, containerPath, `${bundleId}.plist`, inSet, options);
  await emptyAppGroups(udid, await resolveIosAppGroups(udid, bundleId, inSet, options), inSet, options);
}

async function resolveIosDataContainer(
  udid: string,
  appId: string,
  runner: StateCommandRunner,
  options: CommandExecOptions,
  hasAppPath: boolean | undefined,
): Promise<string> {
  const result = await runner.execText('xcrun', ['simctl', 'get_app_container', udid, appId, 'data'], options);
  const containerPath = result.stdout.trim();
  if (result.exitCode !== 0 || containerPath === '' || !existsSync(containerPath)) {
    const detail = result.stderr.trim();
    if (/no such file|not found|not installed|found nothing/i.test(detail)) {
      throw invalidState(`app "${appId}" is not installed on iOS simulator ${udid}${installBeforeRestoreHint(hasAppPath)}`);
    }
    throw commandFailure(`could not locate iOS data container for "${appId}" on simulator ${udid}`, result.stderr);
  }
  return containerPath;
}

async function resolveIosAppGroups(
  udid: string,
  appId: string,
  runner: StateCommandRunner,
  options: CommandExecOptions,
): Promise<Map<string, string>> {
  const result = await runner.execText('xcrun', ['simctl', 'get_app_container', udid, appId, 'groups'], options);
  const groups = new Map<string, string>();
  if (result.exitCode !== 0) {
    const detail = result.stderr.trim();
    if (/no such file|not found|no groups|found nothing/i.test(detail)) {
      return groups;
    }
    throw commandFailure(`could not inspect App Groups for "${appId}" on simulator ${udid}`, result.stderr);
  }
  for (const line of result.stdout.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (trimmed === '') continue;
    const tab = trimmed.indexOf('\t');
    if (tab === -1) continue;
    const groupId = trimmed.slice(0, tab).trim();
    const groupPath = trimmed.slice(tab + 1).trim();
    if (isValidGroupId(groupId) && groupPath !== '') {
      groups.set(groupId, groupPath);
    }
  }
  return groups;
}

async function terminateIosApp(
  udid: string,
  appId: string,
  runner: StateCommandRunner,
  options: CommandExecOptions,
): Promise<void> {
  const result = await runner.execText('xcrun', ['simctl', 'terminate', udid, appId], options);
  if (result.exitCode === 0 || result.exitCode === 3) return;
  const detail = result.stderr.trim();
  if (/found nothing to terminate|not running|no matching/i.test(detail)) return;
  throw commandFailure(`could not terminate iOS app "${appId}" on simulator ${udid}`, result.stderr);
}
