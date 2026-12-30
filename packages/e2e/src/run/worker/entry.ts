import nodeModule from 'node:module';
import { holdSignals } from '../../internal/held-signals.ts';
import { onBun } from '../../internal/runtime.ts';
import type { ChildProcessInbound } from './protocol.ts';

if (!onBun) nodeModule.enableCompileCache?.();

if (process.send === undefined) {
  process.stderr.write('e2e worker requires an IPC channel\n');
  process.exit(1);
}

const ignore = (): void => undefined;
const releaseSignals = holdSignals({ SIGINT: ignore, SIGTERM: ignore, SIGHUP: ignore });

const buffered: ChildProcessInbound[] = [];
const bufferMessage = (message: ChildProcessInbound): void => {
  buffered.push(message);
};
process.on('message', bufferMessage);
const { startWorkerProcess } = await import('./main.ts');
process.off('message', bufferMessage);
if (!process.connected) process.exit(1);
startWorkerProcess(buffered, releaseSignals);
