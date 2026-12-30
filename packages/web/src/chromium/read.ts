import {
  callAborted,
  EngineError,
  OBSERVED_NAME_LIMIT,
  OBSERVED_TEXT_LIMIT,
  raceAbort,
  sameSite,
  TestError,
  withTimeout,
  type EngineCall,
  type EngineObserveOptions,
  type EngineSnapshot,
  type LocatorExpression,
  type NodeRef,
  type SemanticNode,
  type ViewportIntersection,
} from '@e2e-dev/core/engine';
import {
  assembleTree,
  decodeJsonTransfer,
  encodeJsonTransfer,
  CLOSED_SHADOW_ROOTS_KEY,
  REGISTRY_KEY,
  SECURE_FIELD_SELECTOR,
  type AllCandidateFilter,
  type FrameChild,
  type RawObservedNode,
  type SemanticMode,
} from '@e2e-dev/dom';
import { scaledChild, withFrameBox, withoutBoxes, type FrameRead } from '../frame-transform.ts';
import { RefIds } from '../refs.ts';
import { invalidState } from '../support.ts';
import { measureViewportIntersection as measureInPage } from '../viewport-measure.ts';
import { capturePixels } from './capture.ts';
import { isDisconnectedError, isNavigationRaceError, isStaleProtocolError, stale } from './errors.ts';
import { pageRead, type DocumentData } from './in-page/page-read.ts';
import { LOCATE_UNCHANGED, LOCATE_WATCH_KEY, locateWatch } from './locate-watch.ts';
import { newObjectGroup, type CdpFrame, type CdpPage } from './page.ts';

export const ROOT_NODE_ID = 'root';

const MAX_FRAME_DEPTH = 4;

const MAX_OBSERVED_NODES = 3_000;

const FRAME_READ_TIMEOUT_MS = 3_000;

const SETTLE_TIMEOUT_MS = 5_000;

const PIXEL_FALLBACK_RESERVE_MS = 2_000;

const MIN_PIXEL_RETRY_MS = 250;

const MAX_LOCATED_REFS = 4_096;

const NAVIGATION_RETRIES = 3;

interface FrameDocument {
  readonly frameId: string;
  readonly loaderId: string;
  readonly mainWorldId: number;
}

export interface RefHome {
  readonly frameId: string;
  readonly registryId: string;
  readonly framePath: readonly string[];
  readonly documents?: readonly FrameDocument[];
  readonly unique?: { readonly expression: LocatorExpression; readonly settings: ReadSettings; readonly watch?: number };
}

export class CdpRefRegistry {
  private capture = 0;
  private observed = new Map<string, RefHome>();
  private readonly located = new Map<string, RefHome>();
  private root: RefHome | undefined;

  constructor(readonly ids: RefIds = new RefIds()) {}

  reserveIds(count: number): number {
    return this.ids.reserve(count);
  }

  beginCapture(): number {
    this.capture += 1;
    return this.capture;
  }

  publish(capture: number, generation: ReadonlyMap<string, RefHome>, treeUnavailable = false): void {
    if (capture !== this.capture) throw stale('observation capture was superseded');
    if (treeUnavailable) this.located.clear();
    this.observed = new Map(generation);
  }

  setRoot(home: RefHome): void {
    this.root = home;
  }

  observedFrames(id: string, path: readonly string[]): readonly FrameDocument[] | undefined {
    const home = this.observed.get(id);
    if (home?.documents?.length !== path.length || path.some((selector, i) => selector !== home.framePath[i] || selector.includes(' >>> '))) return undefined;
    return home.documents;
  }

  storeLocated(id: string, home: RefHome): void {
    this.located.delete(id);
    this.located.set(id, home);
    for (const oldest of this.located.keys()) {
      if (this.located.size <= MAX_LOCATED_REFS) break;
      this.located.delete(oldest);
    }
  }

  lookup(ref: NodeRef): RefHome {
    if (ref.id === ROOT_NODE_ID) {
      if (this.root === undefined) throw stale('the page has not been read yet');
      return this.root;
    }
    const home = this.located.get(ref.id) ?? this.observed.get(ref.id);
    if (home === undefined) throw stale(`node reference ${ref.id} is stale`);
    return home;
  }

  clear(): void {
    this.capture += 1;
    this.observed = new Map();
    this.located.clear();
    this.root = undefined;
  }
}

export interface ReadSettings {
  readonly testIdAttribute: string;
  readonly site: string | undefined;
  readonly base64Transfer: boolean;
  readonly deviceScaleFactor?: number | undefined;
}

type AriaRead = NonNullable<RawObservedNode['ariaRead']>;

export type PageTextPattern =
  | { readonly kind: 'regexp'; readonly source: string; readonly flags: string; readonly innermost: boolean }
  | { readonly kind: 'string'; readonly value: string; readonly exact: boolean; readonly innermost: boolean };

export type SelectorNarrowStep =
  | { readonly kind: 'text'; readonly pattern: PageTextPattern; readonly negate: boolean }
  | { readonly kind: 'index'; readonly index: 'first' | 'last' | number };

export interface DocumentRead {
  readonly nodes: RawObservedNode[];
  readonly ids: string[];
  readonly truncated: boolean;
  readonly href: string;
  readonly title: string;
  readonly viewport: { readonly width: number; readonly height: number };
  readonly scroll: { readonly x: number; readonly y: number };
  readonly selected: Record<string, string[]>;
  readonly invalid: Record<string, string>;
  readonly order?: Record<string, number>;
  readonly textMatches?: string[][];
  readonly labelMatches?: string[][];
  readonly valued?: string[];
  readonly frameIds: (string | null)[];
}

export interface ReadRequest {
  readonly mode: Extract<SemanticMode, { kind: 'tree' | 'all' }>;
  readonly selectors: readonly string[];
  readonly enterFrames?: boolean;
  readonly textPatterns?: readonly PageTextPattern[];
  readonly labelPatterns?: readonly PageTextPattern[];
  readonly valued?: boolean;
  readonly narrow?: readonly SelectorNarrowStep[];
  readonly narrowWithin?: readonly string[];
  readonly watch?: number;
  readonly scopeChains?: readonly (readonly string[])[];
  readonly keepWithin?: readonly ScopedKeep[];
}

export interface ScopedKeep {
  readonly scopes: readonly string[];
  readonly selector: string;
}

export async function unchangedSinceLocate(page: CdpPage, frameId: string, watch: number): Promise<boolean> {
  const answer = await page.callFunction(frameId, LOCATE_UNCHANGED, [{ value: watch }]).catch(() => undefined);
  return answer?.value === true;
}

const PAGE_READ = `(() => {
  const encodeJsonTransfer = ${encodeJsonTransfer.toString()};
  const locateWatch = ${locateWatch.toString()};
  const REGISTRY_KEY = ${JSON.stringify(REGISTRY_KEY)};
  const CLOSED_SHADOW_ROOTS_KEY = ${JSON.stringify(CLOSED_SHADOW_ROOTS_KEY)};
  const LOCATE_WATCH_KEY = ${JSON.stringify(LOCATE_WATCH_KEY)};
  return ${pageRead.toString()};
})()`;

export async function readDocument(page: CdpPage, frameId: string, settings: ReadSettings, request: ReadRequest): Promise<DocumentRead> {
  const frame = page.frame(frameId);
  if (frame === undefined) throw stale(`frame ${frameId} is no longer in the page`);
  const { session } = frame;
  const options = { testIdAttribute: settings.testIdAttribute, secureFieldSelector: SECURE_FIELD_SELECTOR, mode: request.mode };
  const enterFrames = request.enterFrames ?? request.mode.kind === 'tree';
  const args = [
    { value: options },
    { value: request.selectors },
    { value: settings.base64Transfer },
    { value: enterFrames },
    { value: request.textPatterns ?? [] },
    { value: request.valued === true },
    { value: request.labelPatterns ?? [] },
    { value: request.narrow ?? [] },
    { value: request.narrowWithin ?? [] },
    { value: request.watch ?? null },
    { value: request.scopeChains ?? [] },
    { value: request.keepWithin ?? [] },
  ];
  const readsSelectors = request.selectors.length > 0 || (request.scopeChains?.length ?? 0) > 0 || (request.keepWithin?.length ?? 0) > 0;
  const helpers = ['readSemantics', readsSelectors ? 'queryAll' : null] as const;
  if (!enterFrames) {
    const value: unknown = (await page.callFunction(frameId, PAGE_READ, args, { helpers })).value;
    if (value == null) throw stale('the page answered the read with no data');
    return { ...decodeJsonTransfer(value as DocumentData), frameIds: [] };
  }
  const objectGroup = newObjectGroup();
  let releaseGroup = true;
  try {
    const answer = await page.callFunction(frameId, PAGE_READ, args, { returnByValue: false, objectGroup, helpers });
    if (typeof answer.value === 'string') {
      releaseGroup = false;
      return { ...decodeJsonTransfer(answer.value as DocumentData), frameIds: [] };
    }
    if (answer.objectId === undefined) throw stale('the page answered the read with no data');
    const copy = (objectId: string) => page.callOn<DocumentData>(frameId, objectId, 'function () { return this; }');
    if (answer.subtype !== 'array') return { ...decodeJsonTransfer(await copy(answer.objectId)), frameIds: [] };
    const { result: properties } = await session.send('Runtime.getProperties', { objectId: answer.objectId, ownProperties: true });
    const items = new Map<number, { readonly value?: unknown; readonly objectId?: string | undefined }>();
    for (const property of properties) {
      if (!/^\d+$/.test(property.name) || property.value === undefined) continue;
      items.set(Number(property.name), property.value);
    }
    const first = items.get(0);
    const sent = first?.objectId === undefined ? first?.value : await copy(first.objectId);
    if (sent == null) throw stale('the page answered the read with no data');
    const data = decodeJsonTransfer(sent as DocumentData);
    const frameIds = await Promise.all(
      Array.from({ length: Math.max(0, items.size - 1) }, async (_, index) => {
        const objectId = items.get(index + 1)?.objectId;
        if (objectId === undefined) return null;
        try {
          return (await session.send('DOM.describeNode', { objectId })).node.frameId ?? null;
        } catch {
          return null;
        }
      }),
    );
    return { ...data, frameIds };
  } finally {
    if (releaseGroup) page.releaseGroup(frameId, objectGroup);
  }
}

export interface WalkStep {
  readonly selectors: readonly string[];
  readonly filter?: AllCandidateFilter;
  readonly enterFrames: boolean;
  readonly frameSelectors?: readonly string[];
}

export interface Walk {
  readonly page: CdpPage;
  readonly registry: CdpRefRegistry;
  readonly settings: ReadSettings;
  readonly mode: 'tree' | 'all';
  readonly enterFrames: boolean;
  readonly frameSelectors?: readonly string[];
  readonly selectors: readonly string[];
  readonly filter?: AllCandidateFilter;
  readonly textPatterns?: readonly PageTextPattern[];
  readonly labelPatterns?: readonly PageTextPattern[];
  readonly valued?: boolean;
  readonly steps?: readonly WalkStep[];
  readonly observedFrames?: readonly FrameDocument[];
  readonly narrow?: readonly SelectorNarrowStep[];
  readonly narrowWithin?: readonly string[];
  readonly watch?: number;
  readonly scopeChains?: readonly (readonly string[])[];
  readonly keepWithin?: readonly ScopedKeep[];
  readonly deadline: number;
  readonly signal: AbortSignal;
}

export interface Walked {
  readonly tree: SemanticNode;
  readonly nodeCount: number;
  readonly truncated: boolean;
  readonly truncatedByLimit: boolean;
  readonly truncatedByDeadline: boolean;
  readonly main: DocumentRead;
  readonly location: string;
  readonly selected: Map<string, Set<string>>;
  readonly ariaHidden: Set<string>;
  readonly mixed: Set<string>;
  readonly ariaReads: Map<string, AriaRead>;
  readonly labels: Map<string, readonly string[]>;
  readonly documentOf: Map<string, string>;
  readonly frameDocuments: Map<string, string>;
  readonly loadingFrames: Set<string>;
  readonly frameElements: Set<string>;
  readonly crashedFrames: Set<string>;
  readonly homes: Map<string, RefHome>;
  readonly shadowOrder: Map<string, number>;
  readonly textMatches: readonly Set<string>[];
  readonly labelMatches: readonly Set<string>[];
  readonly valued: Set<string>;
}

class FrameTimeout extends Error {
  constructor(readonly byDeadline = false) {
    super();
  }
}

class OffSiteDocument extends Error {}

function awaitsFirstDocument(walk: Walk, frame: CdpFrame | undefined): boolean {
  return walk.mode !== 'tree' && frame?.url === '' && frame.loading;
}

function withinBudget<T>(work: Promise<T>, ms: number, signal: AbortSignal, onTimeout: () => Error): Promise<T> {
  return withTimeout(raceAbort(work, signal, 'read'), Math.max(1, ms), onTimeout);
}

function isOnSiteFrame(url: string, site: string | undefined): boolean {
  if (url === '' || url === 'about:blank' || url === 'about:srcdoc') return true;
  if (site === undefined) return false;
  const protocol = URL.canParse(url) ? new URL(url).protocol : undefined;
  return protocol !== 'data:' && sameSite(url, site);
}

function documentOf(url: string): string {
  const end = url.search(url.startsWith('file:') ? /[?#]/ : /#/);
  return end === -1 ? url : url.slice(0, end);
}

function observedLocation(href: string, shown: string, site: string | undefined): string {
  if (site !== undefined || !href.startsWith('file:') || documentOf(href) === documentOf(shown)) return shown;
  if (shown.startsWith('file:')) throw stale('the page moved to another file while it was read');
  return href;
}

async function readFrame(walk: Walk, frameId: string, depth: number, budget: number, mainDocument?: string) {
  const { selectors, filter, enterFrames, frameSelectors } = walk.steps?.[depth] ?? walk;
  const { page, registry, settings } = walk;
  const mode: ReadRequest['mode'] = walk.mode === 'tree'
    ? { kind: 'tree', maxNodes: budget, idSeed: registry.reserveIds(budget), nameLimit: OBSERVED_NAME_LIMIT, textLimit: OBSERVED_TEXT_LIMIT }
    : { kind: 'all', maxNodes: budget, idSeed: registry.reserveIds(budget), ...(filter === undefined ? {} : { filter }) };
  const until = depth === 0 ? walk.deadline : Math.min(walk.deadline, Date.now() + FRAME_READ_TIMEOUT_MS);
  const read = await withinBudget(
    readDocument(page, frameId, settings, {
      mode,
      selectors,
      enterFrames,
      ...(walk.textPatterns === undefined ? {} : { textPatterns: walk.textPatterns }),
      ...(walk.labelPatterns === undefined ? {} : { labelPatterns: walk.labelPatterns }),
      ...(walk.valued === undefined ? {} : { valued: walk.valued }),
      ...(depth === 0 && walk.narrow !== undefined ? { narrow: walk.narrow, ...(walk.narrowWithin === undefined ? {} : { narrowWithin: walk.narrowWithin }) } : {}),
      ...(depth === 0 && walk.watch !== undefined ? { watch: walk.watch } : {}),
      ...(depth === 0 && walk.scopeChains !== undefined ? { scopeChains: walk.scopeChains } : {}),
      ...(depth === 0 && walk.keepWithin !== undefined ? { keepWithin: walk.keepWithin } : {}),
    }),
    until - Date.now(),
    walk.signal,
    () => (depth === 0 ? new EngineError('OPERATION_TIMEOUT', 'reading the page timed out', { retryable: false }) : new FrameTimeout(until >= walk.deadline)),
  );
  const invalid = Object.entries(read.invalid)[0];
  if (invalid !== undefined) {
    throw new TestError('INVALID_LOCATOR', `${JSON.stringify(invalid[0])} is not a selector the page can read: ${invalid[1]}`);
  }
  const { nodes } = read;
  const ids = [...read.ids];
  if (ids.length !== nodes.length || nodes.length === 0) throw stale('the page had no document to read');
  const frameNow = page.frame(frameId);
  const shown = frameNow?.url ?? read.href;
  const location = depth === 0 ? observedLocation(read.href, shown, settings.site) : read.href;
  const main = mainDocument ?? documentOf(location);
  if (depth > 0 && walk.mode === 'tree') {
    if (frameNow === undefined) throw stale(`frame ${frameId} is no longer in the page`);
    const readIsApps = isOnSiteFrame(read.href, settings.site) || documentOf(read.href) === main;
    if (!readIsApps || !isOnSiteFrame(frameNow.url, settings.site)) throw new OffSiteDocument();
  }
  return { read, ids, location, main, enterFrames, frameSelectors };
}

function indexDocument(walk: Walk, read: DocumentRead, ids: string[], frameId: string, framePath: readonly string[], documents?: readonly FrameDocument[]) {
  const { nodes } = read;
  const homes = new Map<string, RefHome>();
  for (const id of ids) homes.set(id, { frameId, registryId: id, framePath, ...(documents === undefined ? {} : { documents }) });
  if (framePath.length === 0) {
    const realRoot = ids[0]!;
    walk.registry.setRoot({ frameId, registryId: realRoot, framePath });
    ids[0] = ROOT_NODE_ID;
  }
  const rootAlias = framePath.length === 0 ? read.ids[0] : undefined;
  const alias = (id: string): string => (id === rootAlias ? ROOT_NODE_ID : id);
  const selected = new Map<string, Set<string>>();
  for (const [selector, matched] of Object.entries(read.selected)) selected.set(selector, new Set(matched.map(alias)));
  const textMatches = (walk.textPatterns ?? []).map((_, index) => new Set((read.textMatches?.[index] ?? []).map(alias)));
  const labelMatches = (walk.labelPatterns ?? []).map((_, index) => new Set((read.labelMatches?.[index] ?? []).map(alias)));
  const valued = new Set((read.valued ?? []).map(alias));
  const ariaHidden = new Set(ids.filter((_, index) => nodes[index]?.ariaHidden === true));
  const mixed = new Set(ids.filter((_, index) => nodes[index]?.mixed === true));
  const frameElements = new Set(ids.filter((_, index) => nodes[index]?.frameSelector !== undefined));
  const labels = new Map<string, readonly string[]>();
  const ariaReads = new Map<string, AriaRead>();
  for (const [index, id] of ids.entries()) {
    const found = nodes[index]?.labels;
    if (found !== null && found !== undefined) labels.set(id, found);
    const aria = nodes[index]?.ariaRead;
    if (aria !== undefined) ariaReads.set(id, aria);
  }
  const documentOfId = new Map<string, string>(ids.map((id) => [id, frameId]));
  const shadowOrder = new Map<string, number>(Object.entries(read.order ?? {}).map(([id, root]) => [alias(id), root]));
  return { homes, selected, textMatches, labelMatches, valued, ariaHidden, mixed, frameElements, labels, ariaReads, documentOfId, shadowOrder };
}

function addAll(into: Set<string>, ids: Iterable<string>): void {
  for (const id of ids) into.add(id);
}

function addAllByIndex(into: readonly Set<string>[], matches: readonly Set<string>[]): void {
  for (const [index, ids] of matches.entries()) {
    const target = into[index];
    if (target !== undefined) addAll(target, ids);
  }
}

function isObservedChild(expected: FrameDocument | undefined, selected: ReadonlyMap<string, ReadonlySet<string>>, frameSelectors: readonly string[] | undefined, child: string, childFrame: CdpFrame): boolean {
  const selector = frameSelectors?.[0];
  if (selector === undefined || selected.get(selector)?.size !== 1) return false;
  return expected?.frameId === child && expected.loaderId === childFrame.loaderId && expected.mainWorldId === childFrame.mainWorldId;
}

export async function walkFrames(walk: Walk, frameId: string, framePath: readonly string[], budget: number, mainDocument?: string, documents?: readonly FrameDocument[]): Promise<Walked> {
  const { page, settings } = walk;
  const { read, ids, location, main, enterFrames, frameSelectors } = await readFrame(walk, frameId, framePath.length, budget, mainDocument);
  const { nodes } = read;
  const { homes, selected, textMatches, labelMatches, valued, ariaHidden, mixed, frameElements, labels, ariaReads, documentOfId, shadowOrder } =
    indexDocument(walk, read, ids, frameId, framePath, documents);
  const frameDocuments = new Map<string, string>();
  const crashedFrames = new Set<string>();
  const loadingFrames = new Set<string>();
  let nodeCount = nodes.length;
  let truncated = read.truncated;
  let truncatedByLimit = read.truncated;
  let truncatedByDeadline = false;
  const children = new Map<number, FrameChild>();
  for (let index = 0; index < nodes.length; index += 1) {
    const raw = nodes[index]!;
    if (raw.frame === undefined || raw.frameSelector === undefined) continue;
    const child = read.frameIds[raw.frame];
    if (child === null || child === undefined || !enterFrames) continue;
    if (frameSelectors !== undefined && !frameSelectors.some((selector) => selected.get(selector)?.has(ids[index]!) === true)) continue;
    const childFrame = page.frame(child);
    if (childFrame !== undefined && page.sessionCrashed(childFrame.session)) {
      crashedFrames.add(ids[index]!);
      continue;
    }
    if (awaitsFirstDocument(walk, childFrame)) {
      loadingFrames.add(ids[index]!);
      continue;
    }
    if (childFrame === undefined || childFrame.mainWorldId === undefined) continue;
    if ((walk.mode === 'tree' || walk.observedFrames !== undefined) && !isOnSiteFrame(childFrame.url, settings.site)) continue;
    if (walk.observedFrames !== undefined && !isObservedChild(walk.observedFrames[framePath.length], selected, frameSelectors, child, childFrame)) continue;
    const depthLimit = walk.mode === 'tree' ? MAX_FRAME_DEPTH : 64;
    if (framePath.length >= depthLimit || budget - nodeCount <= 0 || Date.now() >= walk.deadline) {
      truncated = true;
      if (budget - nodeCount <= 0) truncatedByLimit = true;
      if (Date.now() >= walk.deadline) truncatedByDeadline = true;
      continue;
    }
    let geometry: FrameRead;
    let inner: Walked;
    try {
      const until = Math.min(walk.deadline, Date.now() + FRAME_READ_TIMEOUT_MS);
      geometry = await withinBudget(page.frameGeometry(child), until - Date.now(), walk.signal, () => new FrameTimeout(until >= walk.deadline));
      const chain = walk.mode === 'tree'
        ? [...(documents ?? []), { frameId: child, loaderId: childFrame.loaderId, mainWorldId: childFrame.mainWorldId }]
        : undefined;
      inner = await walkFrames(walk, child, [...framePath, raw.frameSelector], budget - nodeCount, main, chain);
    } catch (cause) {
      if (cause instanceof OffSiteDocument) continue;
      if (page.isClosed() || isDisconnectedError(cause) || walk.signal.aborted) throw cause;
      if (cause instanceof FrameTimeout || isStaleProtocolError(cause) || page.frame(child) === undefined) {
        truncated = true;
        if (cause instanceof FrameTimeout && cause.byDeadline) truncatedByDeadline = true;
        continue;
      }
      throw cause;
    }
    nodes[index] = withFrameBox(raw, geometry.box);
    const { inset, scale } = geometry;
    children.set(index, scale === null ? { tree: withoutBoxes(inner.tree), inset } : scaledChild({ tree: inner.tree, inset }, scale));
    frameDocuments.set(ids[index]!, child);
    for (const [id, document] of inner.documentOf) documentOfId.set(id, document);
    for (const [id, document] of inner.frameDocuments) frameDocuments.set(id, document);
    addAll(crashedFrames, inner.crashedFrames);
    addAll(loadingFrames, inner.loadingFrames);
    for (const [id, home] of inner.homes) homes.set(id, home);
    for (const [id, root] of inner.shadowOrder) shadowOrder.set(id, root);
    nodeCount += inner.nodeCount;
    truncated ||= inner.truncated;
    truncatedByLimit ||= inner.truncatedByLimit;
    truncatedByDeadline ||= inner.truncatedByDeadline;
    for (const id of raw.frameHidden === true ? inner.documentOf.keys() : inner.ariaHidden) ariaHidden.add(id);
    addAll(mixed, inner.mixed);
    addAll(frameElements, inner.frameElements);
    for (const [id, aria] of inner.ariaReads) ariaReads.set(id, aria);
    for (const [id, found] of inner.labels) labels.set(id, found);
    for (const [matchedSelector, matched] of inner.selected) {
      const into = selected.get(matchedSelector) ?? new Set<string>();
      addAll(into, matched);
      selected.set(matchedSelector, into);
    }
    addAllByIndex(textMatches, inner.textMatches);
    addAllByIndex(labelMatches, inner.labelMatches);
    addAll(valued, inner.valued);
  }
  return {
    tree: assembleTree(nodes, ids, framePath, children),
    nodeCount,
    truncated,
    truncatedByLimit,
    truncatedByDeadline,
    main: read,
    location,
    selected,
    ariaHidden,
    mixed,
    ariaReads,
    labels,
    documentOf: documentOfId,
    frameDocuments,
    loadingFrames,
    frameElements,
    crashedFrames,
    homes,
    shadowOrder,
    textMatches,
    labelMatches,
    valued,
  };
}

export async function readThroughNavigation<T>(page: CdpPage, deadline: number, signal: AbortSignal, read: () => Promise<T>): Promise<T> {
  for (let tries = 0; ; tries += 1) {
    const generation = page.generation;
    try {
      const result = await read();
      if (page.generation !== generation) throw stale('the page loaded another document while it was read');
      return result;
    } catch (cause) {
      if (page.isClosed()) throw invalidState('the tab closed while it was read');
      const raced = isNavigationRaceError(cause) || (cause instanceof EngineError && cause.code === 'NODE_STALE') || page.generation !== generation;
      if (!raced || signal.aborted || tries + 1 >= NAVIGATION_RETRIES || Date.now() >= deadline) {
        if (raced && !(cause instanceof EngineError)) throw stale('the page loaded another document while it was read', cause);
        throw cause;
      }
      if (isNavigationRaceError(cause)) await page.waitForPendingNavigation(Math.max(1, deadline - Date.now()), signal);
    }
  }
}

export async function observePage(page: CdpPage, registry: CdpRefRegistry, settings: ReadSettings, options: EngineObserveOptions | undefined, call: EngineCall): Promise<EngineSnapshot> {
  const deadline = Date.now() + call.timeoutMs;
  const settle = Math.min(deadline, Date.now() + SETTLE_TIMEOUT_MS) - Date.now();
  await page.waitForLoadState('domcontentloaded', Math.max(1, settle), call.signal).catch(() => undefined);
  if (call.signal.aborted) throw callAborted(call.signal, 'observe');
  const capture = registry.beginCapture();
  const semanticDeadline = options?.pixelFallback === true ? deadline - Math.min(PIXEL_FALLBACK_RESERVE_MS, (deadline - Date.now()) / 4) : deadline;
  const pixelOptions = {
    fullPage: options?.fullPage === true,
    ...(options?.scale === undefined ? {} : { scale: options.scale }),
    ...(settings.deviceScaleFactor === undefined ? {} : { deviceScaleFactor: settings.deviceScaleFactor }),
  };
  const withoutPixels = (cause: unknown): undefined => {
    if (pixelOptions.fullPage && cause instanceof EngineError && cause.code === 'UNSUPPORTED_CAPABILITY') throw cause;
    return undefined;
  };
  const pixels = options?.pixels === true
    ? capturePixels(page, { ...call, timeoutMs: Math.max(1, semanticDeadline - Date.now()) }, pixelOptions).catch(withoutPixels)
    : Promise.resolve(undefined);
  pixels.catch(() => undefined);
  let snapshot: EngineSnapshot;
  try {
    let firstAttempt = true;
    const { walked, shot } = await readThroughNavigation(page, semanticDeadline, call.signal, async () => {
      const generation = page.generation;
      const read = await walkFrames({ page, registry, settings, mode: 'tree', enterFrames: true, selectors: [], deadline: semanticDeadline, signal: call.signal }, page.mainFrame, [], MAX_OBSERVED_NODES);
      if (page.generation !== generation) throw stale('the page loaded another document while it was read');
      let captured = firstAttempt ? await pixels : undefined;
      const shouldRetryShot = firstAttempt ? captured !== undefined && captured.generation !== generation : options?.pixels === true;
      firstAttempt = false;
      if (shouldRetryShot) {
        const left = deadline - Date.now();
        captured = left < MIN_PIXEL_RETRY_MS || page.generation !== generation
          ? undefined
          : await capturePixels(page, { ...call, timeoutMs: left }, pixelOptions).catch(withoutPixels);
        if (captured?.generation !== generation) captured = undefined;
      }
      return { walked: read, shot: captured };
    });
    if (call.signal.aborted) throw callAborted(call.signal, 'observe');
    registry.publish(capture, walked.homes);
    snapshot = {
      location: walked.location,
      root: walked.tree,
      viewport: walked.main.viewport,
      ...(walked.truncated ? { truncated: true } : {}),
      ...(shot === undefined ? {} : { pixels: shot.pixels }),
    };
  } catch (cause) {
    if (options?.pixelFallback !== true || !(cause instanceof EngineError) || cause.code !== 'OPERATION_TIMEOUT') throw cause;
    await pixels;
    const shot = await capturePixels(page, { ...call, timeoutMs: Math.max(1, deadline - Date.now()) }, pixelOptions).catch(() => undefined);
    if (shot === undefined) throw cause;
    const viewport = await page.viewportSize();
    if (page.generation !== shot.generation) throw cause;
    registry.publish(capture, new Map(), true);
    snapshot = {
      location: page.url(),
      root: { ref: { id: ROOT_NODE_ID, revision: '' } },
      viewport,
      truncated: true,
      treeUnavailable: true,
      pixels: shot.pixels,
    };
  }
  return snapshot;
}

async function resolveRef(page: CdpPage, registry: CdpRefRegistry, ref: NodeRef, objectGroup: string): Promise<{ readonly home: RefHome; readonly objectId: string }> {
  const home = registry.lookup(ref);
  if (page.frame(home.frameId) === undefined) throw stale(`node ${ref.id} was in a frame that is no longer in the page`);
  const objectId = await page.resolveRegistryId(home.frameId, home.registryId, objectGroup);
  return { home, objectId };
}

export async function measureCdpViewportIntersection(page: CdpPage, ref: NodeRef, registry: CdpRefRegistry, call: EngineCall): Promise<ViewportIntersection> {
  const objectGroup = newObjectGroup();
  const { home, objectId } = await resolveRef(page, registry, ref, objectGroup);
  try {
    const shown = await page.frameViewShare(home.frameId);
    if (shown === null) {
      await page.resolveRegistryId(home.frameId, home.registryId, objectGroup);
      return { intersects: false, ratio: 0 };
    }
    const isolated = page.isolatedEngine
      ? objectId
      : await page.resolveBackendNode(home.frameId, await page.backendNodeOf(home.frameId, objectId), objectGroup, 'isolated');
    const observed = page.callOn<ViewportIntersection | 'detached' | 'unsupported'>(home.frameId, isolated, `function () { return (${measureInPage.toString()})(this); }`);
    const budget = Math.max(1, Math.min(2_000, call.timeoutMs / 2));
    const geometric = () => page.callNodeOp(home.frameId, objectId, 'viewportIntersection', [shown]);
    const measured = await withinBudget(observed, budget, call.signal, () => new FrameTimeout()).catch((cause: unknown) => {
      if (!(cause instanceof FrameTimeout)) throw cause;
      return 'unanswered' as const;
    });
    if (measured === 'unanswered') return await geometric();
    if (measured === 'detached') throw stale('node is detached; locate it again');
    if (measured === 'unsupported') throw new EngineError('UNSUPPORTED_CAPABILITY', 'the browser has no IntersectionObserver to measure the viewport with', { retryable: false });
    if (home.frameId === page.mainFrame || !measured.intersects) return measured;
    const capped = await geometric();
    return measured.ratio !== undefined && measured.ratio <= capped.ratio ? measured : capped;
  } catch (cause) {
    if (isNavigationRaceError(cause)) throw stale('the page loaded another document while the node was measured', cause);
    throw cause;
  } finally {
    page.releaseGroup(home.frameId, objectGroup);
  }
}
