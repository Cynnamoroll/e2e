import { createHash } from 'node:crypto';
import { createReadStream, createWriteStream } from 'node:fs';
import { mkdir, realpath, stat } from 'node:fs/promises';
import path from 'node:path';
import { Transform } from 'node:stream';
import { pipeline } from 'node:stream/promises';
import { isStrictlyInside } from '@e2e-dev/core/lib/internal/paths';
import { outputLayout } from '../run/output.ts';
import type { Report1Document, ReportAttempt, ReportSerialAttempt } from './build.ts';
import type { ShardInput } from './merge-input.ts';

const COPY_CONCURRENCY = 16;

function shardPrefix(shard: number): string {
  return `shard-${shard}/`;
}

export async function runPool<Item>(items: readonly Item[], limit: number, work: (item: Item) => Promise<void>): Promise<void> {
  let next = 0;
  let failure: { readonly index: number; readonly cause: unknown } | undefined;
  await Promise.all(Array.from({ length: Math.min(limit, items.length) }, async () => {
    while (next < items.length) {
      const index = next++;
      try {
        await work(items[index]!);
      } catch (cause) {
        if (failure === undefined || index < failure.index) failure = { index, cause };
        next = items.length;
        return;
      }
    }
  }));
  if (failure !== undefined) throw failure.cause;
}

export function mergedAttempt<Attempt extends ReportAttempt | ReportSerialAttempt>(attempt: Attempt, shard: number): Attempt {
  const artifacts = attempt.artifacts.map((artifact) => {
    const relative = artifact.path;
    if (relative === undefined) return artifact;
    if (/^[A-Za-z]:/u.test(relative) || relative.includes('\\') || relative.includes('\0') || relative.split('/').some((part) => part === '' || part === '.' || part === '..')) {
      throw new Error(`invalid local artifact path in shard ${shard}`);
    }
    return { ...artifact, path: shardPrefix(shard) + relative };
  });
  return { ...attempt, shard, artifacts };
}

export async function copyMergedArtifacts(report: Report1Document, inputs: readonly ShardInput[], destination: string): Promise<void> {
  const roots = new Map(inputs.map(({ directory, shard }) => [shard.index, outputLayout(directory).results]));
  const copied = new Map<string, Promise<{ size: number; sha256: string }>>();
  const createdDirs = new Map<string, Promise<void>>();
  const tasks: { shard: number; root: string; relative: string; merged: string; artifact: ReportAttempt['artifacts'][number] }[] = [];

  function collect(attempt: ReportAttempt | ReportSerialAttempt): void {
    const shard = attempt.shard;
    const root = shard === undefined ? undefined : roots.get(shard);
    if (shard === undefined || root === undefined) throw new Error('merged attempt has no input shard');
    const prefix = shardPrefix(shard);
    for (const artifact of attempt.artifacts) {
      const merged = artifact.path;
      if (merged !== undefined) tasks.push({ shard, root, relative: merged.slice(prefix.length), merged, artifact });
    }
  }

  for (const group of report.run.serialGroups) for (const attempt of group.attempts) collect(attempt);
  for (const result of report.run.results) for (const attempt of result.attempts) collect(attempt);

  async function copyOnce(shard: number, root: string, relative: string, merged: string): Promise<{ size: number; sha256: string }> {
    const from = await realpath(path.join(root, relative)).catch((cause: unknown) => {
      if (!(cause instanceof Error) || !('code' in cause) || cause.code !== 'ENOENT') throw cause;
      throw new Error(`artifact "${relative}" is missing from shard ${shard}; download the entire shard output`, { cause });
    });
    const source = isStrictlyInside(root, from) ? await stat(from) : undefined;
    if (source === undefined || !source.isFile()) {
      throw new Error(`artifact in shard ${shard} must be a file inside its results directory`);
    }
    const to = path.join(destination, merged);
    const dir = path.dirname(to);
    let creating = createdDirs.get(dir);
    if (creating === undefined) {
      creating = mkdir(dir, { recursive: true }).then(() => undefined);
      createdDirs.set(dir, creating);
    }
    await creating;
    const digest = createHash('sha256');
    let size = 0;
    try {
      await pipeline(
        createReadStream(from),
        new Transform({
          transform(chunk: Buffer, _encoding, callback) {
            size += chunk.length;
            digest.update(chunk);
            callback(null, chunk);
          },
        }),
        createWriteStream(to, { flags: 'wx', mode: source.mode & 0o7777 }),
      );
    } catch (cause) {
      if (cause instanceof Error && 'code' in cause && cause.code === 'EEXIST') {
        throw new Error(`artifact "${relative}" in shard ${shard} collides with another merged artifact`, { cause });
      }
      throw cause;
    }
    return { size, sha256: digest.digest('hex') };
  }

  await runPool(tasks, COPY_CONCURRENCY, async ({ shard, root, relative, merged, artifact }) => {
    let pending = copied.get(merged);
    if (pending === undefined) {
      pending = copyOnce(shard, root, relative, merged);
      copied.set(merged, pending);
    }
    const bytes = await pending;
    if ((artifact.size !== undefined && artifact.size !== bytes.size) ||
        (artifact.sha256 !== undefined && artifact.sha256 !== bytes.sha256)) {
      throw new Error(`artifact "${relative}" in shard ${shard} does not match its recorded size or digest`);
    }
  });
}
