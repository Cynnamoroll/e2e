import { CLOSED_SHADOW_ROOTS_KEY } from '@e2e-dev/dom';

export const LOCATE_WATCH_KEY = 'e2e.locateWatch';

export function locateWatch(arm: boolean, token: number, closedKey: string, watchKey: string): boolean {
  interface Watch {
    readonly token: number;
    readonly roots: number;
    readonly observer: MutationObserver;
    changed: boolean;
  }
  const key = Symbol.for(watchKey);
  const closed = Reflect.get(globalThis, Symbol.for(closedKey)) as WeakMap<Element, ShadowRoot> | undefined;
  const roots: (Document | ShadowRoot)[] = [document];
  for (let at = 0; at < roots.length; at += 1) {
    for (const element of roots[at]!.querySelectorAll('*')) {
      const shadow = element.shadowRoot ?? closed?.get(element);
      if (shadow !== null && shadow !== undefined) roots.push(shadow);
    }
  }
  const current = Reflect.get(globalThis, key) as Watch | undefined;
  if (!arm) {
    if (current?.token !== token) return false;
    if (current.observer.takeRecords().length > 0) current.changed = true;
    return !current.changed && current.roots === roots.length;
  }
  current?.observer.disconnect();
  const watch: Watch = {
    token,
    roots: roots.length,
    changed: false,
    observer: new MutationObserver(() => {
      watch.changed = true;
      watch.observer.disconnect();
    }),
  };
  for (const root of roots) watch.observer.observe(root, { subtree: true, childList: true, attributes: true, characterData: true });
  Reflect.set(globalThis, key, watch);
  return true;
}

export const LOCATE_UNCHANGED = `function (token) {
  return (${locateWatch.toString()})(false, token, ${JSON.stringify(CLOSED_SHADOW_ROOTS_KEY)}, ${JSON.stringify(LOCATE_WATCH_KEY)});
}`;
