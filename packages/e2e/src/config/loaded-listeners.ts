/**
 * Registry of callbacks told each config this process loads. Apart from
 * `load.ts` so telemetry can subscribe at CLI startup without loading the
 * TypeScript/ESM config loader.
 */

import type { E2EConfig } from '../run-types.ts';

type ConfigLoadedListener = (config: E2EConfig, configPath: string) => void;

/** Every listener `onConfigLoaded` registered, told each config this process loads. */
const loadedListeners = new Set<ConfigLoadedListener>();

/**
 * Tells `listener` the raw export and path of every config this process
 * loads from now on, whichever command loads it: the CLI turns telemetry off this way
 * for a config that says `telemetry: false`. Returns the unsubscribe.
 */
export function onConfigLoaded(listener: ConfigLoadedListener): () => void {
  loadedListeners.add(listener);
  return () => void loadedListeners.delete(listener);
}

/** Notifies every registered listener that `config` was loaded from `configPath`. */
export function notifyConfigLoaded(config: E2EConfig, configPath: string): void {
  for (const listener of loadedListeners) listener(config, configPath);
}
