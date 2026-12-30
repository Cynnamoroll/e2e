import { InfrastructureError } from '@e2e-dev/core/engine';
import { Ffmpeg } from '@e2e-dev/dom';

type Env = Readonly<Record<string, string | undefined>>;

const ffmpeg = new Ffmpeg((message, cause) => new InfrastructureError('ELECTRON_INSTALL_FAILED', message, { cause }));

export function ensureFfmpeg(env: Env, signal: AbortSignal): Promise<string> {
  return ffmpeg.ensure(env, signal);
}
