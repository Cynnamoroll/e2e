import { createHash } from 'node:crypto';
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import type { ReportAttempt, ReportSystemLoad } from '../../src/report/build.ts';
import { copyMergedArtifacts, mergedAttempt, runPool } from '../../src/report/merge-artifacts.ts';
import { mergeShardReports } from '../../src/report/merge.ts';
import type { ShardInput } from '../../src/report/merge-input.ts';
import { reportAttempt, reportDocument, reportResult } from '../helpers/report.ts';

const dirs: string[] = [];
afterAll(() => {
  for (const dir of dirs) rmSync(dir, { recursive: true, force: true });
});

function tempDir(): string {
  const dir = realpathSync(mkdtempSync(path.join(tmpdir(), 'e2e-merge-artifacts-')));
  dirs.push(dir);
  return dir;
}

function shard(index: number, systemLoad?: ReportSystemLoad): ShardInput {
  return {
    directory: `shard-${index}`,
    document: reportDocument({ id: `run-${index}`, shard: { index, total: 2 }, ...(systemLoad === undefined ? {} : { systemLoad }) }),
    shard: { index, total: 2 },
    carriedInterruptions: new Set(),
  };
}

describe('mergeShardReports', () => {
  it("keeps each shard's systemLoad on its merge entry and gives the merged run none of its own", () => {
    const load: ReportSystemLoad = {
      workers: 4,
      cpus: 2,
      samples: 9,
      saturatedPercent: 78,
      peakCpuPercent: 100,
      peakEventLoopDelayMs: 30,
      peakMemoryPercent: 64,
      warning: 'runner ran near capacity (CPU 100%; saturated 78% of run), which can cause timeouts and flakes; try lowering workers (currently 4) or sharding',
    };
    const { report } = mergeShardReports([shard(2), shard(1, load)]);
    expect(report.run.merge?.shards.map((entry) => [entry.index, entry.systemLoad])).toEqual([
      [1, load],
      [2, undefined],
    ]);
    expect(report.run.merge?.shards[1]).not.toHaveProperty('systemLoad');
    expect(report.run).not.toHaveProperty('systemLoad');
  });
});

function artifactRecord(relative: string, bytes: Buffer, overrides: Partial<ReportAttempt['artifacts'][number]> = {}): ReportAttempt['artifacts'][number] {
  return {
    id: relative,
    kind: 'log',
    mediaType: 'application/octet-stream',
    redaction: 'complete',
    producer: { kind: 'attempt' },
    path: relative,
    size: bytes.length,
    sha256: createHash('sha256').update(bytes).digest('hex'),
    ...overrides,
  };
}

describe('copyMergedArtifacts', () => {
  it('copies artifacts concurrently, deduplicates shared paths, handles empty files, and checks each reference digest', async () => {
    const root = tempDir();
    const shardDir = path.join(root, 'shard-1');
    const resultsDir = path.join(shardDir, 'results');
    const destination = path.join(root, 'merged');
    mkdirSync(path.join(resultsDir, 'shared'), { recursive: true });
    const sharedBytes = Buffer.alloc(128 * 1024, 0x61);
    const emptyBytes = Buffer.alloc(0);
    writeFileSync(path.join(resultsDir, 'shared', 'common.bin'), sharedBytes);
    writeFileSync(path.join(resultsDir, 'shared', 'empty.log'), emptyBytes);
    const uniqueFiles = Array.from({ length: 20 }, (_, index) => {
      const relative = `batch/item-${index}.log`;
      const content = Buffer.from(`payload-${index}`);
      mkdirSync(path.join(resultsDir, 'batch'), { recursive: true });
      writeFileSync(path.join(resultsDir, relative), content);
      return { relative, content };
    });
    const input: ShardInput = {
      directory: shardDir,
      document: reportDocument({ id: 'run-1', shard: { index: 1, total: 1 } }),
      shard: { index: 1, total: 1 },
      carriedInterruptions: new Set(),
    };
    const results = [
      reportResult({
        id: 'shared-a',
        attempts: [mergedAttempt(reportAttempt({
          artifacts: [
            artifactRecord('shared/common.bin', sharedBytes),
            artifactRecord('shared/empty.log', emptyBytes, { sha256: 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855' }),
          ],
        }), 1)],
      }),
      reportResult({
        id: 'shared-b',
        attempts: [mergedAttempt(reportAttempt({ artifacts: [artifactRecord('shared/common.bin', sharedBytes)] }), 1)],
      }),
      ...uniqueFiles.map(({ relative, content }, index) => reportResult({
        id: `unique-${index}`,
        attempts: [mergedAttempt(reportAttempt({ artifacts: [artifactRecord(relative, content)] }), 1)],
      })),
    ];

    await copyMergedArtifacts(reportDocument({ results }), [input], destination);
    expect(readFileSync(path.join(destination, 'shard-1', 'shared', 'common.bin'))).toEqual(sharedBytes);
    expect(readFileSync(path.join(destination, 'shard-1', 'shared', 'empty.log'))).toEqual(emptyBytes);
    for (const { relative, content } of uniqueFiles) {
      expect(readFileSync(path.join(destination, 'shard-1', relative))).toEqual(content);
    }

    const mismatched = reportDocument({
      results: [
        reportResult({ id: 'ok', attempts: [mergedAttempt(reportAttempt({ artifacts: [artifactRecord('shared/common.bin', sharedBytes)] }), 1)] }),
        reportResult({ id: 'bad', attempts: [mergedAttempt(reportAttempt({ artifacts: [artifactRecord('shared/common.bin', sharedBytes, { size: 1 })] }), 1)] }),
      ],
    });
    await expect(copyMergedArtifacts(mismatched, [input], path.join(root, 'mismatched')))
      .rejects.toThrow('artifact "shared/common.bin" in shard 1 does not match its recorded size or digest');

    const missingShard = reportDocument({ results: [reportResult({ id: 'no-shard', attempts: [reportAttempt()] })] });
    await expect(copyMergedArtifacts(missingShard, [input], path.join(root, 'missing-shard')))
      .rejects.toThrow('merged attempt has no input shard');
  });

  it('preserves restrictive source permissions and fails closed on destination collisions', async () => {
    const root = tempDir();
    const shardDir = path.join(root, 'shard-1');
    const sourceFile = path.join(shardDir, 'results', 'shared', 'secret.log');
    const content = Buffer.from('restricted-output');
    mkdirSync(path.dirname(sourceFile), { recursive: true });
    writeFileSync(sourceFile, content);
    if (process.platform !== 'win32') chmodSync(sourceFile, 0o600);
    const input: ShardInput = {
      directory: shardDir,
      document: reportDocument({ id: 'run-1', shard: { index: 1, total: 1 } }),
      shard: { index: 1, total: 1 },
      carriedInterruptions: new Set(),
    };
    const document = reportDocument({
      results: [reportResult({
        id: 'restricted',
        attempts: [mergedAttempt(reportAttempt({ artifacts: [artifactRecord('shared/secret.log', content)] }), 1)],
      })],
    });

    const destination = path.join(root, 'merged-mode');
    await copyMergedArtifacts(document, [input], destination);
    const expectedMode = process.platform === 'win32' ? statSync(sourceFile).mode & 0o777 : 0o600;
    expect(statSync(path.join(destination, 'shard-1', 'shared', 'secret.log')).mode & 0o777).toBe(expectedMode);

    const collidingDestination = path.join(root, 'merged-collision');
    const preExisting = path.join(collidingDestination, 'shard-1', 'shared', 'secret.log');
    mkdirSync(path.dirname(preExisting), { recursive: true });
    writeFileSync(preExisting, 'existing');
    await expect(copyMergedArtifacts(document, [input], collidingDestination))
      .rejects.toThrow('artifact "shared/secret.log" in shard 1 collides with another merged artifact');
    expect(readFileSync(preExisting, 'utf8')).toBe('existing');
  });
});

describe('runPool', () => {
  it('throws the lowest-index error when a later item fails before an earlier one', async () => {
    const rejectors: ((error: Error) => void)[] = [];
    let started = 0;
    let allStarted!: () => void;
    const ready = new Promise<void>((resolve) => {
      allStarted = resolve;
    });
    const pending = runPool([0, 1, 2], 3, (item) => new Promise<void>((_resolve, reject) => {
      rejectors[item] = reject;
      if (++started === 3) allStarted();
    }));
    await ready;
    rejectors[2]!(new Error('third failed'));
    await Promise.resolve();
    rejectors[0]!(new Error('first failed'));
    rejectors[1]!(new Error('second failed'));
    await expect(pending).rejects.toThrow('first failed');
  });
});
