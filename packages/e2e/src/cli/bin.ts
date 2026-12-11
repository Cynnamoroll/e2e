#!/usr/bin/env node
import { unsupportedRuntimeMessage } from '../internal/runtime.ts';
import { packageVersion } from '@e2e-dev/core/lib/internal/package-version';
import { ignoreBrokenPipes } from './broken-pipe.ts';
import type { DoctorReport } from './doctor.ts';

/** Whether `args` ask for `e2e doctor --json`, which a host parses even when the runtime is refused. */
function wantsDoctorJson(args: readonly string[]): boolean {
  return args[0] === 'doctor' && args.includes('--json');
}

ignoreBrokenPipes([process.stdout, process.stderr]);

const args = process.argv.slice(2);

// Checked before the CLI module loads: that module and its dependencies are
// what an old runtime would fail on, with a stack trace instead of a sentence.
const unsupported = unsupportedRuntimeMessage();
if (unsupported !== undefined) {
  if (wantsDoctorJson(args)) {
    const version = packageVersion(import.meta.url, '../../package.json', '0.0.0');
    const report: DoctorReport = { schemaVersion: 'doctor-1', version, ok: false, checks: [{ id: 'node', status: 'fail', message: unsupported }] };
    // Exits once the report is flushed: a host reading a pipe would otherwise get it cut short.
    await new Promise((resolve) => process.stdout.write(`${JSON.stringify(report, null, 2)}\n`, resolve));
  } else {
    process.stderr.write(`${unsupported}\n`);
  }
  process.exit(2);
}

// Fast path: `--version` / `-v` alone prints the version with no session, telemetry, or command graph.
if (args.length === 1 && (args[0] === '--version' || args[0] === '-v')) {
  process.stdout.write(`${packageVersion(import.meta.url, '../../package.json', '0.0.0')}\n`);
  process.exitCode = 0;
} else {
  const { main } = await import('./index.ts');
  await main(process.argv);
  const pureHelp = args.length === 0 || (args.length === 1 && (args[0] === '--help' || args[0] === '-h'));
  if (!pureHelp) {
    const { exitAfterGrace, exitIfStopped } = await import('./run-output.ts');
    await exitIfStopped();
    exitAfterGrace();
  }
}
