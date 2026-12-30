import { execFileSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';

const HERE = import.meta.dirname;
const JAVA = path.join(HERE, 'java', 'dev', 'e2e', 'android');
const PREBUILT = path.join(HERE, 'prebuilt');
const BUILD_TOOLS = '36.1.0';
const PLATFORM = 'android-36';
const MIN_SDK = '28';
const ENTRY_DATE = '1980-01-01T00:00:02Z';
const OUTPUTS = ['e2e-android.dex', 'e2e-android.apk', 'sources.txt', 'e2e-android.axml'];

const { values } = parseArgs({ options: { check: { type: 'boolean', default: false } } });
const windows = process.platform === 'win32';

function sdkRoot(): string {
  const local = process.env.LOCALAPPDATA;
  const usual = { darwin: path.join(homedir(), 'Library', 'Android', 'sdk'), win32: path.join(local ?? '', 'Android', 'Sdk') }[process.platform as string];
  const candidates = [process.env.ANDROID_HOME, process.env.ANDROID_SDK_ROOT, usual ?? path.join(homedir(), 'Android', 'Sdk')];
  const found = candidates.find((dir) => dir !== undefined && existsSync(path.join(dir, 'platforms', PLATFORM, 'android.jar')) && existsSync(path.join(dir, 'build-tools', BUILD_TOOLS)));
  if (found === undefined) throw new Error(`no Android SDK with ${PLATFORM} and build-tools ${BUILD_TOOLS}: run sdkmanager "platforms;${PLATFORM}" "build-tools;${BUILD_TOOLS}" and set ANDROID_HOME`);
  return found;
}

function jdkTool(name: string): string {
  const home = process.env.JAVA_HOME;
  return home === undefined || home === '' ? name : path.join(home, 'bin', windows ? `${name}.exe` : name);
}

function run(file: string, args: readonly string[], cwd?: string): void {
  try {
    execFileSync(file, args, { stdio: ['ignore', 'pipe', 'pipe'], encoding: 'utf8', cwd });
  } catch (cause) {
    const { stdout, stderr } = cause as { stdout?: string; stderr?: string };
    throw new Error(`${path.basename(file)} failed\n${stdout ?? ''}${stderr ?? ''}`, { cause });
  }
}

function sourceStamp(): string {
  const sources = [path.join(HERE, 'AndroidManifest.xml'), ...readdirSync(JAVA).toSorted().map((name) => path.join(JAVA, name))];
  let hash = 0xcbf29ce484222325n;
  for (const source of sources) {
    for (const byte of Buffer.from(readFileSync(source, 'utf8').replaceAll('\r\n', '\n'))) hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 0x100000001b3n);
  }
  return hash.toString(16).padStart(16, '0');
}

function build(out: string): void {
  const sdk = sdkRoot();
  const jar = path.join(sdk, 'platforms', PLATFORM, 'android.jar');
  const tools = path.join(sdk, 'build-tools', BUILD_TOOLS);
  const lib = path.join(tools, 'lib');
  const work = mkdtempSync(path.join(tmpdir(), 'e2e-android-server-'));
  try {
    const classes = path.join(work, 'classes');
    mkdirSync(classes);
    const sources = readdirSync(JAVA).toSorted().map((name) => path.join(JAVA, name));
    const bootClasspath = [jar, path.join(tools, 'core-lambda-stubs.jar')].join(path.delimiter);
    run(jdkTool('javac'), ['-nowarn', '-source', '8', '-target', '8', '-Xlint:-options', '-encoding', 'UTF-8', '-g:none', '-bootclasspath', bootClasspath, '-d', classes, ...sources]);
    const compiled = path.join(classes, 'dev', 'e2e', 'android');
    run(jdkTool('java'), ['-cp', path.join(lib, 'd8.jar'), 'com.android.tools.r8.D8', '--release', '--min-api', MIN_SDK, '--lib', jar, '--output', work, ...readdirSync(compiled).toSorted().map((name) => path.join(compiled, name))]);
    const stamp = sourceStamp();
    const unsigned = path.join(work, 'unsigned.apk');
    const versionCode = String(Number(BigInt(`0x${stamp}`) & 0x3fffffffn) + 1);
    run(path.join(tools, windows ? 'aapt2.exe' : 'aapt2'), ['link', '--manifest', path.join(HERE, 'AndroidManifest.xml'), '-I', jar, '--min-sdk-version', MIN_SDK, '--target-sdk-version', '36', '--version-code', versionCode, '--version-name', stamp, '-o', unsigned]);
    run(jdkTool('jar'), ['--extract', '--file', unsigned, 'AndroidManifest.xml'], work);
    cpSync(path.join(work, 'AndroidManifest.xml'), path.join(out, 'e2e-android.axml'));
    run(jdkTool('jar'), ['--update', '--no-manifest', '--date', ENTRY_DATE, '--file', unsigned, '-C', work, 'classes.dex']);
    const aligned = path.join(work, 'aligned.apk');
    run(path.join(tools, windows ? 'zipalign.exe' : 'zipalign'), ['4', unsigned, aligned]);
    const key = ['--ks', path.join(HERE, 'debug.keystore'), '--ks-pass', 'pass:android'];
    run(jdkTool('java'), ['-jar', path.join(lib, 'apksigner.jar'), 'sign', ...key, '--v4-signing-enabled', 'false', '--out', path.join(out, 'e2e-android.apk'), aligned]);
    cpSync(path.join(work, 'classes.dex'), path.join(out, 'e2e-android.dex'));
    writeFileSync(path.join(out, 'sources.txt'), `${stamp}\n`);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

const started = performance.now();
if (values.check) {
  const fresh = mkdtempSync(path.join(tmpdir(), 'e2e-android-check-'));
  try {
    build(fresh);
    const stale = OUTPUTS.filter((name) => !existsSync(path.join(PREBUILT, name)) || !readFileSync(path.join(fresh, name)).equals(readFileSync(path.join(PREBUILT, name))));
    if (stale.length > 0) throw new Error(`prebuilt ${stale.join(', ')} differ from a fresh build: run \`node crates/e2e-mobile-core/android-server/build.ts\``);
  } finally {
    rmSync(fresh, { recursive: true, force: true });
  }
} else {
  mkdirSync(PREBUILT, { recursive: true });
  build(PREBUILT);
}
const sizes = OUTPUTS.slice(0, 2).map((name) => `${name} ${readFileSync(path.join(PREBUILT, name)).length} B`);
process.stdout.write(`${values.check ? 'checked' : 'built'} ${sizes.join(', ')} in ${Math.round(performance.now() - started)} ms\n`);
