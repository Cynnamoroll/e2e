/**
 * The CLI session event and base telemetry event contract. Apart from
 * `events.ts` so CLI startup does not pull in report, runner, or action-name
 * modules.
 */

import type { JsonValue } from '@e2e-dev/core/lib/types';
import { errorCodeToken } from './token.ts';

export interface TelemetryEvent {
  readonly name: string;
  readonly properties: Readonly<Record<string, JsonValue>>;
  /** When the event happened, RFC 3339; the flush time when absent. */
  readonly at?: string;
}

/** One per CLI invocation: which command, with which flags. */
export const EVENT_CLI_SESSION = 'e2e_cli_session';
/** The session's error code for a flag or argument commander rejected; no runner code exists for it. */
export const USAGE_ERROR_CODE = 'CLI_USAGE';

/** How the invocation ended, known only once the command has returned or thrown. */
export interface SessionEnd {
  readonly exitCode: number;
  /** The runner code of the failure that ended the command before it could run; undefined when nothing did. */
  readonly errorCode: string | undefined;
  readonly elapsedMs: number;
}

/** The session: the command and its flag names, and how it ended once that is known. */
export function cliSessionEvent(command: string, flags: readonly string[], ended?: SessionEnd): TelemetryEvent {
  return {
    name: EVENT_CLI_SESSION,
    properties: {
      command,
      flags: [...flags],
      ...(ended === undefined
        ? {}
        : {
            exit_code: ended.exitCode,
            error_code: ended.errorCode === undefined ? null : errorCodeToken(ended.errorCode),
            duration_ms: Math.max(0, Math.round(ended.elapsedMs)),
          }),
    },
  };
}
