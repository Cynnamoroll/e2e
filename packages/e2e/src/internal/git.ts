import { execFile } from 'node:child_process';
import path from 'node:path';
import { E2EError } from '@e2e-dev/core/lib/internal/errors';
import { budgetText } from '@e2e-dev/core/lib/internal/time';

export const COMMIT_HASH = /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/u;

export interface GitResult {
  readonly exitCode: number;
  readonly stdout: string;
  readonly stderr: string;
}

interface GitOptions {
  readonly signal?: AbortSignal;
  readonly maxBuffer?: number;
  readonly env?: Readonly<Record<string, string | undefined>> | undefined;
}

export class GitFailure extends Error {}

export function runGit(cwd: string, args: readonly string[], options: GitOptions = {}): Promise<GitResult> {
  const { signal, maxBuffer = 1024 * 1024 } = options;
  return new Promise((resolve, reject) => {
    execFile('git', args, { cwd, signal, maxBuffer, windowsHide: true, encoding: 'utf8', env: { ...process.env, ...options.env } }, (error, stdout, stderr) => {
      if (error === null) {
        resolve({ exitCode: 0, stdout, stderr });
        return;
      }
      if (typeof error.code === 'number') {
        resolve({ exitCode: error.code, stdout, stderr });
        return;
      }
      if (signal?.aborted) reject(error);
      else if (error.code === 'ENOENT') reject(new GitFailure('git was not found'));
      else if (error.code === 'ERR_CHILD_PROCESS_STDIO_MAXBUFFER') reject(new GitFailure(`git ${commandOf(args)} printed more than ${maxBuffer / 1024 / 1024} MiB`));
      else reject(new GitFailure(`git ${commandOf(args)}: ${error.message}`));
    });
  });
}

function commandOf(args: readonly string[]): string {
  return args.find((arg) => !arg.startsWith('-')) ?? '';
}

export async function git(cwd: string, args: readonly string[]): Promise<string | undefined> {
  try {
    const result = await runGit(cwd, args, { signal: AbortSignal.timeout(1_000) });
    return result.exitCode === 0 ? result.stdout.trim() : undefined;
  } catch {
    return undefined;
  }
}

export const GIT_MAX_BUFFER = 256 * 1024 * 1024;

export async function gitOutput(cwd: string, args: readonly string[], signal: AbortSignal, env?: Readonly<Record<string, string>>): Promise<string> {
  const result = await runGit(cwd, args, { signal, maxBuffer: GIT_MAX_BUFFER, env });
  if (result.exitCode !== 0) throw new GitFailure(gitFailureText(args, result));
  return result.stdout;
}

export function gitFailureText(args: readonly string[], result: GitResult): string {
  const lines = result.stderr.split('\n').map((line) => line.trim()).filter((line) => line !== '');
  const said = [...(lines.find((line) => /^(fatal|error): /u.test(line)) ?? lines[0] ?? `exited with code ${result.exitCode}`).replace(/^(fatal|error): /u, '')];
  return `git ${commandOf(args)}: ${said.length <= 200 ? said.join('') : `${said.slice(0, 199).join('')}…`}`;
}

export async function repositoryRoot(cwd: string, signal: AbortSignal): Promise<string> {
  const root = (await rootBesideGitDir(cwd, signal)) ?? withoutNewline(await gitOutput(cwd, ['rev-parse', '--show-toplevel'], signal));
  if (root === '') throw new GitFailure('git rev-parse --show-toplevel printed no repository root');
  return root;
}

async function rootBesideGitDir(cwd: string, signal: AbortSignal): Promise<string | undefined> {
  const { GIT_DIR: gitDir, GIT_WORK_TREE: workTree } = process.env;
  if (gitDir === undefined || workTree !== undefined || !path.isAbsolute(gitDir)) return undefined;
  const [named, discovered] = await Promise.all([
    runGit(cwd, ['rev-parse', '--absolute-git-dir'], { signal }),
    runGit(cwd, ['rev-parse', '--absolute-git-dir', '--show-toplevel'], { signal, env: { GIT_DIR: undefined } }),
  ]);
  if (named.exitCode !== 0 || discovered.exitCode !== 0 || !discovered.stdout.startsWith(named.stdout)) return undefined;
  return withoutNewline(discovered.stdout.slice(named.stdout.length));
}

function withoutNewline(output: string): string {
  return output.replace(/\r?\n$/u, '');
}

export async function filesChanged(root: string, base: string, signal: AbortSignal): Promise<string[]> {
  const diff = await gitOutput(root, ['diff', '--name-only', '--no-renames', '--no-ext-diff', '-z', base, '--'], signal);
  return diff.split('\0').filter((file) => file !== '');
}

export type GitBudgetFailure = { readonly kind: 'interrupted' } | { readonly kind: 'failed'; readonly why: string; readonly cause: unknown };

export async function withGitBudget<T>(interrupt: AbortSignal, budgetMs: number, work: (signal: AbortSignal) => Promise<T>, failure: (failed: GitBudgetFailure) => Error): Promise<T> {
  const deadline = new AbortController();
  const timer = setTimeout(() => deadline.abort(), budgetMs);
  try {
    return await work(AbortSignal.any([interrupt, deadline.signal]));
  } catch (cause) {
    if (interrupt.aborted) throw failure({ kind: 'interrupted' });
    if (cause instanceof E2EError) throw cause;
    if (deadline.signal.aborted) throw failure({ kind: 'failed', why: `git did not answer within ${budgetText(budgetMs)}`, cause });
    const why = cause instanceof GitFailure ? cause.message : String(cause);
    throw failure({ kind: 'failed', why, cause });
  } finally {
    clearTimeout(timer);
  }
}
