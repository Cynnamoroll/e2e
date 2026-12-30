type StopSignal = 'SIGINT' | 'SIGTERM' | 'SIGHUP';

let delivered = false;

export function deliveredHeldSignal(): boolean {
  return delivered;
}

export function holdSignals(own: Readonly<Record<StopSignal, () => void>>): () => void {
  const signals = Object.keys(own) as StopSignal[];
  // oxlint-disable-next-line typescript/unbound-method -- applied with the caller's own `this`
  const emit = process.emit;
  let holding = true;
  let received: { readonly signal: StopSignal; readonly args: readonly unknown[] } | undefined;

  const holdingEmit = function (this: NodeJS.Process, event: string | symbol, ...args: unknown[]): boolean {
    const signal = holding ? signals.find((candidate) => candidate === event) : undefined;
    if (signal === undefined) return Reflect.apply(emit, this, [event, ...args]);
    received ??= { signal, args };
    own[signal]();
    return true;
  } as typeof process.emit;

  process.emit = holdingEmit;
  for (const signal of signals) process.on(signal, own[signal]);

  return () => {
    if (!holding) return;
    holding = false;
    if (process.emit === holdingEmit) process.emit = emit;
    for (const signal of signals) process.off(signal, own[signal]);
    if (received === undefined || process.listenerCount(received.signal) === 0) return;
    delivered = true;
    const stillHandled = (): void => undefined;
    process.on(received.signal, stillHandled);
    try {
      Reflect.apply(emit, process, [received.signal, ...received.args]);
    } finally {
      process.off(received.signal, stillHandled);
    }
  };
}
