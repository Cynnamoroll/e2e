import { holdSignals } from '../internal/held-signals.ts';
import { killManagedProcessGroups } from '../run/managed-process.ts';

const SAME_PRESS_MS = 50;

const inTerminal = (): boolean => [process.stdin, process.stdout, process.stderr].some((stream) => stream.isTTY === true);

export class SignalLadder {
  private readonly graceful = new AbortController();
  private readonly forced = new AbortController();

  get interruptSignal(): AbortSignal {
    return this.graceful.signal;
  }

  get forceSignal(): AbortSignal {
    return this.forced.signal;
  }

  escalate(exit: (code: number) => void = (code) => process.exit(code)): void {
    if (!this.graceful.signal.aborted) {this.graceful.abort();}
    else if (!this.forced.signal.aborted) {this.forced.abort();}
    else {
      killManagedProcessGroups();
      exit(130);
    }
  }

  arm(exit: (code: number) => void = (code) => process.exit(code)): () => void {
    let last: { readonly signal: NodeJS.Signals; readonly at: number } | undefined;
    const handler = (signal: NodeJS.Signals) => (): void => {
      const at = performance.now();
      if (inTerminal() && last?.signal === signal && at - last.at < SAME_PRESS_MS) return;
      last = { signal, at };
      this.escalate(exit);
    };
    return holdSignals({
      SIGINT: handler('SIGINT'),
      SIGTERM: handler('SIGTERM'),
      SIGHUP: () => this.graceful.abort(),
    });
  }
}
