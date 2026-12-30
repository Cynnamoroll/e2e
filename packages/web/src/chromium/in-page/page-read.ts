import type * as Dom from '@e2e-dev/dom';
import type { locateWatch as LocateWatch } from '../locate-watch.ts';
import type { DocumentRead, PageTextPattern, ReadRequest, ScopedKeep, SelectorNarrowStep } from '../read.ts';

declare const encodeJsonTransfer: typeof Dom.encodeJsonTransfer;
declare const locateWatch: typeof LocateWatch;
declare const REGISTRY_KEY: typeof Dom.REGISTRY_KEY;
declare const CLOSED_SHADOW_ROOTS_KEY: typeof Dom.CLOSED_SHADOW_ROOTS_KEY;
declare const LOCATE_WATCH_KEY: string;

type QueryRoot = Document | Element | ShadowRoot;

type QueryAll = (roots: QueryRoot | readonly QueryRoot[], selector: string) => Element[];

type Registry = ReadonlyMap<string, WeakRef<Element>>;

type Stamped = Element & { readonly [key: symbol]: unknown };

export type DocumentData = Dom.JsonTransfer<Omit<DocumentRead, 'frameIds'>>;

export function pageRead(
  readSemantics: typeof Dom.readSemanticsFunction,
  queryAll: QueryAll | null,
  options: { readonly testIdAttribute: string; readonly secureFieldSelector: string; readonly mode: ReadRequest['mode'] },
  selectors: readonly string[],
  base64: boolean,
  enterFrames: boolean,
  textPatterns: readonly PageTextPattern[],
  collectValued: boolean,
  labelPatterns: readonly PageTextPattern[],
  narrow: readonly SelectorNarrowStep[],
  narrowWithin: readonly string[],
  watch: number | null,
  scopeChains: readonly (readonly string[])[],
  keepWithin: readonly ScopedKeep[],
): DocumentData | [DocumentData, ...(Element | null)[]] {
  if (watch !== null) locateWatch(true, watch, CLOSED_SHADOW_ROOTS_KEY, LOCATE_WATCH_KEY);
  const query = queryAll!;
  const REF_KEY = Symbol.for('e2e.observation.ref');
  const refOf = (element: Element): unknown => (element as Stamped)[REF_KEY];
  const nodeProto = Object.getPrototypeOf(Element.prototype) as object | null;
  const nodeProperty = (name: string): PropertyDescriptor | undefined => (nodeProto === null ? undefined : Object.getOwnPropertyDescriptor(nodeProto, name));
  const elementGetter = (name: string): PropertyDescriptor['get'] => Object.getOwnPropertyDescriptor(Element.prototype, name)?.get;
  const getNodeType: ((this: Node) => number) | undefined = nodeProperty('nodeType')?.get;
  const getNodeName: ((this: Node) => string) | undefined = nodeProperty('nodeName')?.get;
  const getOwnerDocument: ((this: Node) => Document) | undefined = nodeProperty('ownerDocument')?.get;
  const getFirstChild: ((this: Node) => ChildNode | null) | undefined = nodeProperty('firstChild')?.get;
  const getNextSibling: ((this: Node) => ChildNode | null) | undefined = nodeProperty('nextSibling')?.get;
  const getFirstElementChild: ((this: Element) => Element | null) | undefined = elementGetter('firstElementChild');
  const getNextElementSibling: ((this: Element) => Element | null) | undefined = elementGetter('nextElementSibling');
  const getShadowRoot: ((this: Element) => ShadowRoot | null) | undefined = elementGetter('shadowRoot');
  const getInputValue: ((this: HTMLInputElement) => string) | undefined = typeof HTMLInputElement === 'function' ? Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.get : undefined;
  const rawGetAttribute = Element.prototype.getAttribute;
  const getRootNodeFn: unknown = nodeProperty('getRootNode')?.value;
  const nodeTypeOf = (node: Node): number => (getNodeType ? getNodeType.call(node) : node.nodeType);
  const nodeNameOf = (node: Node): string => (getNodeName ? getNodeName.call(node) : node.nodeName);
  const ownerDocOf = (node: Element | ShadowRoot): Document => (getOwnerDocument ? getOwnerDocument.call(node) : node.ownerDocument);
  const firstChildOf = (node: Node): ChildNode | null => (getFirstChild ? getFirstChild.call(node) : node.firstChild);
  const nextSiblingOf = (node: Node): ChildNode | null => (getNextSibling ? getNextSibling.call(node) : node.nextSibling);
  const firstElChild = (el: Element): Element | null => (nodeTypeOf(el) === 1 && getFirstElementChild ? getFirstElementChild.call(el) : el.firstElementChild);
  const nextElSibling = (el: Element): Element | null => (getNextElementSibling ? getNextElementSibling.call(el) : el.nextElementSibling);
  const openShadowOf = (el: Element): ShadowRoot | null => (getShadowRoot ? getShadowRoot.call(el) : el.shadowRoot);
  const getAttr = (el: Element, attr: string): string | null => rawGetAttribute.call(el, attr);
  const rootNodeOf = (node: Node): Node => (typeof getRootNodeFn === 'function' ? getRootNodeFn.call(node) as Node : node.getRootNode());
  const isElement = (node: Node): node is Element => nodeTypeOf(node) === 1;
  const normalizeText = (text: string): string => text.replace(/[\u200b\u00ad]/g, '').trim().replace(/\s+/g, ' ');
  const skipForText = (element: Element | ShadowRoot): boolean => {
    const name = nodeNameOf(element);
    const head = ownerDocOf(element).head as HTMLHeadElement | null;
    return name === 'SCRIPT' || name === 'NOSCRIPT' || name === 'STYLE' || (head !== null && head.contains(element));
  };
  const domTexts = new Map<Element | ShadowRoot, string>();
  const domTextOf = (root: Element | ShadowRoot): string => {
    const known = domTexts.get(root);
    if (known !== undefined) return known;
    let full = '';
    if (skipForText(root)) {
      domTexts.set(root, full);
      return full;
    }
    const input = nodeNameOf(root) === 'INPUT' ? root as HTMLInputElement : undefined;
    if (input !== undefined && (input.type === 'submit' || input.type === 'button' || input.type === 'reset')) {
      full = getInputValue ? getInputValue.call(input) : input.value;
    } else {
      for (let child = firstChildOf(root); child !== null; child = nextSiblingOf(child)) {
        if (nodeTypeOf(child) === 3) full += child.nodeValue || '';
        else if (isElement(child)) full += domTextOf(child);
      }
      const open = isElement(root) ? openShadowOf(root) : null;
      if (open) full += domTextOf(open);
    }
    domTexts.set(root, full);
    return full;
  };
  const compilePageText = (pattern: PageTextPattern): ((full: string) => boolean) => {
    if (pattern.kind === 'regexp') {
      const re = new RegExp(pattern.source, pattern.flags);
      return (full) => {
        re.lastIndex = 0;
        return re.test(full);
      };
    }
    if (pattern.exact) {
      const needle = normalizeText(pattern.value);
      return (full) => normalizeText(full) === needle;
    }
    const needle = normalizeText(pattern.value).toLowerCase();
    return (full) => normalizeText(full).toLowerCase().includes(needle);
  };
  const narrowed = (found: readonly Element[], step: SelectorNarrowStep): Element[] => {
    if (step.kind === 'text') {
      const test = compilePageText(step.pattern);
      return found.filter((el) => test(domTextOf(el)) !== step.negate);
    }
    const picked = step.index === 'last' ? found.at(-1) : found[step.index === 'first' ? 0 : step.index];
    return picked === undefined ? [] : [picked];
  };
  const matched = Object.create(null) as Record<string, Element[]>;
  const invalid = Object.create(null) as Record<string, string>;
  const keep = new Set<Element>();
  const narrowing = narrow.length > 0 && selectors.length === 1;
  let roots: Document | Element[] = document;
  if (narrowing) {
    for (const scope of narrowWithin) {
      try {
        roots = query(roots, scope);
      } catch (error) {
        invalid[scope] = error instanceof Error ? error.message : String(error);
        roots = [];
        break;
      }
    }
  }
  for (const selector of selectors) {
    try {
      let found = query(roots, selector);
      if (narrowing) {
        for (const step of narrow) found = narrowed(found, step);
      }
      matched[selector] = found;
      for (const element of found) keep.add(element);
    } catch (error) {
      invalid[selector] = error instanceof Error ? error.message : String(error);
    }
  }
  for (const chain of scopeChains) {
    let found: Element[] | undefined;
    try {
      for (const selector of chain) found = query(found ?? document, selector);
    } catch {
      continue;
    }
    for (const element of found ?? []) keep.add(element);
  }
  const registryNow = (): Registry | undefined => Reflect.get(globalThis, Symbol.for(REGISTRY_KEY)) as Registry | undefined;
  const kept = registryNow();
  for (const { scopes, selector } of keepWithin) {
    const within: Element[] = [];
    for (const id of scopes) {
      const element = kept?.get(id)?.deref();
      if (element !== undefined && element.isConnected) within.push(element);
    }
    if (within.length === 0) continue;
    try {
      for (const element of query(within, selector)) keep.add(element);
    } catch {
      continue;
    }
  }
  if ((document.documentElement as Element | null) === null) {
    return encodeJsonTransfer({ nodes: [], ids: [], truncated: false, href: location.href, title: '', viewport: { width: innerWidth, height: innerHeight }, scroll: { x: scrollX, y: scrollY }, selected: {}, invalid }, base64);
  }
  const closedRoots = Reflect.get(globalThis, Symbol.for(CLOSED_SHADOW_ROOTS_KEY)) as WeakMap<Element, ShadowRoot> | undefined;
  const texts = textPatterns.map((pattern) => ({ innermost: pattern.innermost, test: compilePageText(pattern), hits: [] as Element[] }));
  for (const { innermost, test, hits } of texts) {
    if (!innermost) continue;
    const walkText = (root: Element): boolean => {
      let anyChild = false;
      for (let child = firstElChild(root); child !== null; child = nextElSibling(child)) {
        if (walkText(child)) anyChild = true;
      }
      const open = openShadowOf(root);
      if (open) {
        for (let child = open.firstElementChild; child !== null; child = nextElSibling(child)) walkText(child);
      }
      const closed = closedRoots?.get(root);
      if (closed) {
        for (let child = closed.firstElementChild; child !== null; child = nextElSibling(child)) walkText(child);
      }
      const matches = test(domTextOf(root));
      const shadowMatches = open !== null && test(domTextOf(open));
      if (matches && !anyChild && !shadowMatches && !skipForText(root)) {
        hits.push(root);
        if (!enterFrames && options.mode.kind === 'all' && options.mode.filter !== undefined) keep.add(root);
      }
      return matches;
    };
    walkText(document.documentElement);
  }
  const read = readSemantics(document.documentElement, { ...options, registry: REGISTRY_KEY, keep });
  const registry = registryNow();
  const elementOf = (id: string): Element | undefined => registry?.get(id)?.deref();
  const listed = new Set<unknown>(read.ids);
  const listedIds = (elements: readonly Element[]): string[] => elements.map(refOf).filter((id): id is string => listed.has(id));
  const selected = Object.create(null) as Record<string, string[]>;
  for (const [selector, elements] of Object.entries(matched)) selected[selector] = listedIds(elements);
  const matchTexts = (): string[][] => {
    const matches = texts.map(({ innermost, test, hits }) => ({ innermost, test, ids: listedIds(hits) }));
    if (matches.some(({ innermost }) => !innermost)) {
      for (const id of read.ids) {
        const element = elementOf(id);
        if (element === undefined || refOf(element) !== id) continue;
        const full = domTextOf(element);
        for (const { innermost, test, ids } of matches) {
          if (!innermost && test(full)) ids.push(id);
        }
      }
    }
    return matches.map(({ ids }) => ids);
  };
  const matchLabels = (): string[][] => {
    const labelsByRoot = new Map<Node, Map<Element, HTMLLabelElement[]>>();
    const controlOf: ((this: HTMLLabelElement) => HTMLElement | null) | undefined = Object.getOwnPropertyDescriptor(HTMLLabelElement.prototype, 'control')?.get;
    const labelsOf = (element: Element): readonly HTMLLabelElement[] => {
      const root = rootNodeOf(element) as Document | ShadowRoot | Element;
      let byControl = labelsByRoot.get(root);
      if (byControl === undefined) {
        byControl = new Map();
        labelsByRoot.set(root, byControl);
        if (controlOf !== undefined && typeof root.querySelectorAll === 'function') {
          for (const label of root.querySelectorAll('label')) {
            if (label.namespaceURI !== 'http://www.w3.org/1999/xhtml') continue;
            const control = controlOf.call(label);
            if (control === null) continue;
            const labels = byControl.get(control);
            if (labels === undefined) byControl.set(control, [label]);
            else labels.push(label);
          }
        }
      }
      return byControl.get(element) ?? [];
    };
    const getAriaLabelledByElements: ((this: Element) => readonly Element[] | null) | undefined = elementGetter('ariaLabelledByElements');
    const primaryLabelsOf = (element: Element): string[] => {
      const labelledByElements = getAriaLabelledByElements?.call(element);
      if (labelledByElements && labelledByElements.length > 0) {
        return Array.from(labelledByElements, (target) => domTextOf(target));
      }
      const labelledBy = getAttr(element, 'aria-labelledby');
      if (labelledBy !== null && labelledBy.trim() !== '') {
        const root = rootNodeOf(element) as Document | ShadowRoot;
        const byId = typeof root.getElementById === 'function' ? root : ownerDocOf(element);
        const parts: string[] = [];
        for (const token of labelledBy.trim().split(/\s+/)) {
          const target = byId.getElementById(token);
          if (target !== null) parts.push(domTextOf(target));
        }
        if (parts.length > 0) return parts;
      }
      const ariaLabel = getAttr(element, 'aria-label');
      if (ariaLabel !== null && ariaLabel.trim() !== '') return [ariaLabel];
      return labelsOf(element).map((label) => domTextOf(label));
    };
    const labels = labelPatterns.map((pattern) => ({ test: compilePageText(pattern), ids: [] as string[] }));
    for (const id of read.ids) {
      const element = elementOf(id);
      if (element === undefined) continue;
      const values = primaryLabelsOf(element);
      if (values.length === 0) continue;
      for (const { test, ids } of labels) {
        if (values.some(test)) ids.push(id);
      }
    }
    return labels.map(({ ids }) => ids);
  };
  const holdsValue = (id: string): boolean => {
    const element = elementOf(id);
    if (element?.namespaceURI !== 'http://www.w3.org/1999/xhtml') return false;
    if (element.localName !== 'input') return element.localName === 'textarea' || element.localName === 'select';
    const { type } = element as HTMLInputElement;
    return type !== 'checkbox' && type !== 'radio';
  };
  const shadowOrder = (): Record<string, number> => {
    const order = Object.create(null) as Record<string, number>;
    const shadowRootOf = (element: Element): ShadowRoot | undefined => {
      const root = rootNodeOf(element) as Node & { readonly host?: unknown };
      return root.nodeType !== 11 || root.host == null ? undefined : root as ShadowRoot;
    };
    const rootOf = new Map<string, ShadowRoot>();
    const hosted = new Map<Node, ShadowRoot[]>();
    const adopt = (root: ShadowRoot): void => {
      const above = rootNodeOf(root.host);
      const beside = hosted.get(above);
      if (beside !== undefined) {
        if (!beside.includes(root)) beside.push(root);
        return;
      }
      hosted.set(above, [root]);
      const outer = shadowRootOf(root.host);
      if (outer !== undefined) adopt(outer);
    };
    for (const id of read.ids) {
      const element = elementOf(id);
      if (element === undefined) continue;
      const root = shadowRootOf(element);
      if (root === undefined) continue;
      rootOf.set(id, root);
      adopt(root);
    }
    if (rootOf.size === 0) return order;
    const isClosed = (root: ShadowRoot): boolean => root.mode === 'closed' || closedRoots?.get(root.host) === root;
    const sortRoots = (above: Node): ShadowRoot[] => (hosted.get(above) ?? []).toSorted((a, b) => (a.host.compareDocumentPosition(b.host) & 4 ? -1 : 1));
    const closedList: ShadowRoot[] = [];
    const collectClosed = (above: Node): void => {
      for (const root of sortRoots(above)) {
        if (isClosed(root)) closedList.push(root);
        collectClosed(root);
      }
    };
    collectClosed(document);
    const ranks = new Map<ShadowRoot, number>();
    const rankOpen = (above: Node): void => {
      for (const root of sortRoots(above)) {
        if (isClosed(root)) continue;
        ranks.set(root, ranks.size + 1);
        rankOpen(root);
      }
    };
    rankOpen(document);
    for (const closed of closedList) {
      ranks.set(closed, ranks.size + 1);
      rankOpen(closed);
    }
    for (const [id, root] of rootOf) {
      const rank = ranks.get(root);
      if (rank !== undefined) order[id] = rank;
    }
    return order;
  };
  const sent = encodeJsonTransfer({
    nodes: read.nodes,
    ids: read.ids,
    truncated: read.truncated,
    href: location.href,
    title: document.title,
    viewport: { width: innerWidth, height: innerHeight },
    scroll: { x: scrollX, y: scrollY },
    selected,
    invalid,
    order: options.mode.kind === 'all' ? shadowOrder() : {},
    ...(texts.length === 0 ? {} : { textMatches: matchTexts() }),
    ...(labelPatterns.length === 0 ? {} : { labelMatches: matchLabels() }),
    ...(collectValued ? { valued: read.ids.filter(holdsValue) } : {}),
  }, base64);
  if (!enterFrames) return sent;
  const frames: (Element | null)[] = [];
  for (let index = 0; index < read.nodes.length; index += 1) {
    const at = read.nodes[index]!.frame;
    if (at !== undefined) frames[at] = elementOf(read.ids[index]!) ?? null;
  }
  return frames.length === 0 ? sent : [sent, ...frames];
}

export function scopedQuery(queryAll: QueryAll, ids: readonly string[], selector: string): (string | null)[] | null {
  const REF_KEY = Symbol.for('e2e.observation.ref');
  const registry = Reflect.get(globalThis, Symbol.for(REGISTRY_KEY)) as Registry | undefined;
  const scopes: Element[] = [];
  for (const id of ids) {
    const element = registry?.get(id)?.deref();
    if (element === undefined || !element.isConnected) return null;
    scopes.push(element);
  }
  return queryAll(scopes, selector).map((element) => {
    const ref = (element as Stamped)[REF_KEY];
    return typeof ref === 'string' ? ref : null;
  });
}

export function candidateScopedQuery(queryAll: QueryAll, ids: readonly string[], selectors: readonly string[]): Record<string, Record<string, (string | null)[]>> | null {
  const REF_KEY = Symbol.for('e2e.observation.ref');
  const registry = Reflect.get(globalThis, Symbol.for(REGISTRY_KEY)) as Registry | undefined;
  const out = Object.create(null) as Record<string, Record<string, (string | null)[]>>;
  for (const id of ids) {
    const element = registry?.get(id)?.deref();
    if (element === undefined || !element.isConnected) return null;
    const per = Object.create(null) as Record<string, (string | null)[]>;
    for (const selector of selectors) {
      per[selector] = queryAll(element, selector).map((matched) => {
        const ref = (matched as Stamped)[REF_KEY];
        return typeof ref === 'string' ? ref : null;
      });
    }
    out[id] = per;
  }
  return out;
}
