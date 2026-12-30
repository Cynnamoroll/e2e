import { FIRST_SCREEN, TestError, type EngineScreenList, type LocatorExpression, type NodeRef } from '@e2e-dev/core/engine';
import { invalidState, notActionable, stale } from './errors.ts';
import type { PageTarget } from './page.ts';

export const ROOT_ID = 'window';

export interface AppWindow {
  readonly page: PageTarget;
  readonly serial: number;
}

export function nodeId(window: AppWindow, generation: number, id: string): string {
  return `${window.serial}.${generation}.${id}`;
}

export function screenId(window: AppWindow): string {
  return String(window.serial);
}

export type CallWindow = { readonly kind: 'window'; readonly window: AppWindow } | { readonly kind: 'none' } | { readonly kind: 'closed'; readonly screen: string };

export function closedScreen(screen: string): TestError {
  return new TestError('ACTION_FAILED', `${screen === FIRST_SCREEN ? 'the first screen, the one `screen` stays on,' : 'the screen'} has closed; context.screens() lists the open ones`);
}

export class Windows {
  private readonly byPage = new Map<PageTarget, AppWindow>();
  private readonly openedBesideOthers = new Set<PageTarget>();
  private shownWindow: AppWindow | undefined;
  onShown: ((window: AppWindow | undefined) => void) | undefined;
  private history: AppWindow[] = [];
  private firstSerial: number | undefined;
  private nextSerial = 1;
  private readonly crashed = new Set<PageTarget>();
  private readonly locators = new Map<string, LocatorExpression>();

  private get shown(): AppWindow | undefined {
    return this.shownWindow;
  }

  private set shown(window: AppWindow | undefined) {
    if (window === this.shownWindow) return;
    this.shownWindow = window;
    this.onShown?.(window);
  }

  attach(page: PageTarget): void {
    if (this.open().length > 0) this.openedBesideOthers.add(page);
  }

  add(page: PageTarget): AppWindow | undefined {
    const besideOthers = this.openedBesideOthers.delete(page);
    if (this.byPage.has(page) || page.isClosed()) return undefined;
    const window: AppWindow = { page, serial: this.nextSerial++ };
    if (!besideOthers && this.open().length === 0) this.firstSerial = window.serial;
    this.byPage.set(page, window);
    this.shown ??= window;
    page.on('close', () => this.discard(page));
    return window;
  }

  discard(page: PageTarget): void {
    this.openedBesideOthers.delete(page);
    const window = this.byPage.get(page);
    this.byPage.delete(page);
    if (window !== undefined && this.shown === window) this.shown = this.fallback(window);
  }

  markCrashed(page: PageTarget): void {
    this.crashed.add(page);
  }

  markLoaded(page: PageTarget): void {
    this.crashed.delete(page);
  }

  isCrashed(window: AppWindow): boolean {
    return this.crashed.has(window.page);
  }

  clear(): void {
    this.crashed.clear();
    this.locators.clear();
    this.byPage.clear();
    this.openedBesideOthers.clear();
    this.shown = undefined;
    this.history = [];
  }

  private showWindow(window: AppWindow): void {
    if (this.shown !== undefined && this.shown !== window) this.history = [...this.history.filter((each) => each !== this.shown && each !== window), this.shown];
    this.shown = window;
  }

  private fallback(closed: AppWindow | undefined): AppWindow | undefined {
    const open = this.open();
    const opener = closed?.page.opener === undefined ? undefined : open.find((window) => window.page === closed.page.opener);
    this.history = this.history.filter((window) => open.includes(window) && window !== opener);
    return opener ?? this.history.pop() ?? open.at(-1);
  }

  has(page: PageTarget): boolean {
    return this.byPage.has(page);
  }

  isShownPage(page: PageTarget): boolean {
    return this.shown?.page === page;
  }

  open(): AppWindow[] {
    return [...this.byPage.values()].filter(isOpen).toSorted((a, b) => a.serial - b.serial);
  }

  current(): AppWindow | undefined {
    if (this.shown !== undefined && isOpen(this.shown)) return this.shown;
    this.shown = this.fallback(this.shown);
    return this.shown;
  }

  require(): AppWindow {
    const window = this.current();
    if (window === undefined) throw invalidState('the app has no open window');
    return window;
  }

  startOn(window: AppWindow): void {
    this.firstSerial = window.serial;
  }

  isFirst(window: AppWindow): boolean {
    return this.firstSerial === window.serial;
  }

  first(): AppWindow | undefined {
    return this.open().find((window) => window.serial === this.firstSerial);
  }

  includes(window: AppWindow): boolean {
    return this.byPage.get(window.page) === window && isOpen(window);
  }

  async screens(title: (window: AppWindow) => Promise<string>): Promise<EngineScreenList> {
    const titled = await Promise.all(this.open().map(async (window) => ({ window, title: await title(window) })));
    const shown = this.current();
    const first = this.first();
    const screens = titled
      .filter(({ window }) => this.includes(window))
      .map(({ window, title: read }) => ({ id: screenId(window), title: read, location: window.page.url() }));
    return { screens, primaryId: first && screenId(first), activeId: shown && screenId(shown) };
  }

  resolve(screen: string | undefined): CallWindow {
    if (screen === undefined) {
      const window = this.current();
      return window === undefined ? { kind: 'none' } : { kind: 'window', window };
    }
    const open = this.open();
    if (screen === FIRST_SCREEN && open.length === 0) return { kind: 'none' };
    const window = open.find((each) => screen === FIRST_SCREEN ? this.isFirst(each) : screenId(each) === screen);
    return window === undefined ? { kind: 'closed', screen } : { kind: 'window', window };
  }

  bind(ref: NodeRef, screen?: string): { readonly window: AppWindow; readonly node: string } {
    const match = /^(\d+)\.(\d+)\.(n\d+)$/.exec(ref.id);
    if (match === null) throw stale(`node ${ref.id} is not a node of this app`);
    const where = this.resolve(screen);
    if (where.kind === 'closed') throw closedScreen(where.screen);
    if (where.kind === 'none' || where.window.serial !== Number(match[1])) throw stale(screen === undefined ? `node ${ref.id} is in a window that is not shown now` : `node ${ref.id} is in another window than the one the call names`);
    const { window } = where;
    if (window.page.generation !== Number(match[2])) throw stale(`node ${ref.id} is in a document the window no longer shows`);
    return { window, node: match[3]! };
  }

  rememberLocator(refs: readonly NodeRef[], expression: LocatorExpression): void {
    if (refs.length === 1) this.locators.set(refs[0]!.id, expression);
    else for (const ref of refs) this.locators.delete(ref.id);
  }

  locatorOf(ref: NodeRef): LocatorExpression | undefined {
    return this.locators.get(ref.id);
  }

  show(index: number): AppWindow {
    const open = this.open();
    const window = open[index];
    if (window === undefined) throw notActionable(`no such window: the app has ${windowCount(open.length)} open`);
    this.showWindow(window);
    return window;
  }

  activate(window: AppWindow): void {
    if (!this.open().includes(window)) throw new TestError('ACTION_FAILED', 'the window has closed');
    this.showWindow(window);
  }
}

function windowCount(count: number): string {
  return `${count} window${count === 1 ? '' : 's'}`;
}

function isOpen(window: AppWindow): boolean {
  return !window.page.isClosed() && !window.page.url().startsWith('devtools://');
}
