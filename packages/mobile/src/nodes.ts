/**
 * Projection of an agent-device accessibility snapshot onto the contract's
 * `SemanticNode` tree. agent-device hands back a flat list with tree
 * coordinates (`index`, `parentIndex`, `depth`) and platform element types;
 * this module rebuilds the tree, maps the types onto the closed role
 * vocabulary `screen.getByRole` and trace relocation speak, and mints the
 * ids the surface owns.
 */

import type { CaptureSnapshotResult, SnapshotNode } from 'agent-device';
import type { SemanticNode, ViewportSize } from '@e2e-dev/core/engine';
import type { Rect } from './support.ts';

/**
 * One agent-device snapshot node as this engine reads it: agent-device's own
 * node type, every field optional, since the projection tolerates each one
 * missing (a fixture, a producer that does not read it).
 */
export type RawNode = Readonly<Partial<SnapshotNode>>;

/** One projected node with what the surface needs to act on it and to answer selector terms. */
export interface ProjectedNode {
  readonly id: string;
  /** agent-device ref without its `@` prefix; empty for a node the runner cannot act on. */
  readonly ref: string;
  /** Platform element type, lower-cased (`text-field`, `cell`, `navigation-bar`). */
  readonly kind: string;
  readonly raw: RawNode;
  readonly node: SemanticNode;
  readonly parent: ProjectedNode | undefined;
}

export interface ProjectedSnapshot {
  /** The device's top-level elements (windows, the application node); the surface wraps them in one root. */
  readonly roots: readonly SemanticNode[];
  /** Every node in document order, parents before children. */
  readonly index: readonly ProjectedNode[];
  readonly viewport: ViewportSize | undefined;
  /** The agent-device capture the refs were issued from; undefined from one that reports none. */
  readonly refsGeneration: number | undefined;
}

/**
 * Platform element types onto the role vocabulary. Anything not listed keeps
 * its lower-cased type as the role, so no information is lost; the map only
 * makes the common controls answer the same `getByRole` a browser does.
 */
const ROLE_MAP: Readonly<Record<string, string>> = {
  button: 'button',
  link: 'link',
  'text-field': 'textbox',
  textfield: 'textbox',
  'search-field': 'textbox',
  'text-view': 'textbox',
  'edit-text': 'textbox',
  'secure-text-field': 'textbox',
  securetextfield: 'textbox',
  switch: 'switch',
  toggle: 'switch',
  checkbox: 'checkbox',
  'check-box': 'checkbox',
  slider: 'slider',
  image: 'image',
  'image-view': 'image',
  'static-text': 'text',
  text: 'text',
  cell: 'listitem',
  'list-item': 'listitem',
  'table-cell': 'listitem',
  'collection-cell': 'listitem',
  tab: 'tab',
  'tab-bar-item': 'tab',
  'tab-bar-button': 'tab',
  'tab-bar': 'tablist',
  'tab-group': 'tablist',
  'segmented-control': 'tablist',
  menu: 'menu',
  'menu-bar': 'menubar',
  'menu-item': 'menuitem',
  'menu-bar-item': 'menuitem',
  'menu-button': 'menuitem',
  toolbar: 'toolbar',
  'radio-group': 'radiogroup',
  'radio-button': 'radio',
  stepper: 'spinbutton',
  'table-row': 'row',
  alert: 'alert',
  dialog: 'dialog',
  sheet: 'dialog',
  'action-sheet': 'dialog',
  heading: 'heading',
  header: 'heading',
  'navigation-bar': 'navigation',
  // A spinner says something is happening; a bar says how far along it is.
  'activity-indicator': 'status',
  'progress-indicator': 'progressbar',
};

const SECURE_KINDS = new Set(['secure-text-field', 'securetextfield', 'password-field']);
const TEXT_INPUT_ROLES = new Set(['textbox', 'searchbox', 'combobox']);

/**
 * Whether a node may take typed text: a text input role, or an `other` (only
 * iOS reports one, for an element it did not classify) that holds a value or
 * nothing but text. agent-device 0.21.33's simulator AX tree reports a
 * custom-drawn field (Compose Multiplatform, Flutter) that way: a filled one
 * with its text as the value, an empty one over the placeholder it draws.
 * A childless, valueless `other`, such as a React Native `Pressable`, and a
 * container of controls stay refused.
 */
export function mayTakeText(node: SemanticNode): boolean {
  if (node.role === undefined) return false;
  if (TEXT_INPUT_ROLES.has(node.role)) return true;
  if (node.role !== 'other') return false;
  if (node.value !== undefined) return true;
  const children = node.children ?? [];
  return children.length > 0 && children.every((child) => child.role === 'text' && child.children === undefined);
}

/** Roles `toBeEmpty` reads by value, as Playwright reads an input or textarea. */
const FIELD_ROLES: ReadonlySet<string> = new Set(['textbox', 'searchbox']);

/**
 * The node a locate hands the harness, with the `empty` state `toBeEmpty`
 * reads: empty when it holds no content (`holdsContent`). A secure field gets
 * no state, as it withholds its value. Observations leave the state out: it
 * is no use to the model.
 */
export function withEmptyState(node: SemanticNode): SemanticNode {
  if (node.states?.secure === true) return node;
  return { ...node, states: { ...node.states, empty: !holdsContent(node) } };
}

/**
 * Whether the node holds content: a text field its value, as it is, so its
 * label or hint never counts; a secure field nothing, so a container does not
 * tell whether one is filled; any other node its own text or value, or any
 * node below it that holds content. Fields go by role, not `mayTakeText`: an
 * iOS `other` holding only text is as often a container as a drawn field.
 */
function holdsContent(node: SemanticNode): boolean {
  if (node.states?.secure === true) return false;
  if (node.role !== undefined && FIELD_ROLES.has(node.role)) return (node.value ?? '') !== '';
  return (node.text ?? '').trim() !== '' || (node.value ?? '').trim() !== '' || (node.children ?? []).some(holdsContent);
}

const CHECKABLE_ROLES = new Set(['switch', 'checkbox']);
const CHECKED_VALUES = new Set(['1', 'on', 'true', 'checked', 'selected']);
const UNCHECKED_VALUES = new Set(['0', 'off', 'false', 'unchecked']);
/** Platform element types that are the soft keyboard or one of its keys, as agent-device names them. */
const KEYBOARD_KINDS: ReadonlySet<string> = new Set(['keyboard', 'key']);

/**
 * Whether a raw node is the soft keyboard: the keyboard element or one of
 * its keys (a capture can list keys with no keyboard around them), or the
 * suggestion strip UIKit draws along its top edge (`UISystemInputAssistantView`),
 * which XCTest lists beside the keyboard, not inside it.
 */
function isKeyboardElement(node: RawNode): boolean {
  return node.identifier === 'SystemInputAssistantView' || typeInfoOf(node).isKeyboard;
}

/** Whether `rect` overlaps a screen of size `screen`. */
function overlapsScreen(rect: Rect, screen: ViewportSize): boolean {
  return rect.x < screen.width && rect.x + rect.width > 0 && rect.y < screen.height && rect.y + rect.height > 0;
}

/**
 * Whether the tree lists the soft keyboard drawn on screen: a keyboard or a
 * key with a nonzero frame that overlaps the screen. The suggestion strip
 * alone is not one: with a hardware keyboard, XCTest lists the strip and no
 * keys. A keyboard left in the tree off screen after it was dismissed is not
 * one either, and with no viewport and no window to bound the screen nothing
 * counts, since the tree's own extent would hold the keyboard it is asked
 * about.
 */
export function keyboardOnScreen(nodes: readonly RawNode[], viewport: ViewportSize | undefined): boolean {
  const screen = viewport ?? screenOf(nodes);
  if (screen === undefined) return false;
  for (let i = 0; i < nodes.length; i += 1) {
    const node = nodes[i]!;
    const rect = node.rect;
    if (
      rect !== undefined &&
      rect.width > 0 &&
      rect.height > 0 &&
      node.visibleToUser !== false &&
      typeInfoOf(node).isKeyboard &&
      overlapsScreen(rect, screen)
    ) {
      return true;
    }
  }
  return false;
}

/**
 * The top edge of the highest keyboard element drawn on `viewport`, the
 * suggestion strip included, so a drag that starts above it starts on
 * neither the keys nor the strip; undefined when there is none.
 */
export function keyboardElementsTop(nodes: readonly RawNode[], viewport: ViewportSize): number | undefined {
  let top = Infinity;
  for (let i = 0; i < nodes.length; i += 1) {
    const node = nodes[i]!;
    const rect = node.rect;
    if (
      rect !== undefined &&
      rect.width > 0 &&
      rect.height > 0 &&
      node.visibleToUser !== false &&
      isKeyboardElement(node) &&
      overlapsScreen(rect, viewport) &&
      rect.y < top
    ) {
      top = rect.y;
    }
  }
  return top === Infinity ? undefined : top;
}

/**
 * The band the soft keyboard covers: the frame the capture's producer
 * measured or derived, else the keyboard elements in the tree (the keys and
 * the suggestion strip above them), from the highest one's top edge to the
 * bottom of the screen, since the dock under the keys is the keyboard's too.
 * agent-device's iOS simulator capture publishes no frame, only the elements.
 * A producer that saw no docked keyboard (`absent`, a rejected tree, a probe
 * that says hidden) leaves no band, whatever the tree holds.
 */
export function keyboardBand(
  nodes: readonly RawNode[],
  fact: CaptureSnapshotResult['keyboard'],
  viewport: ViewportSize | undefined,
): Rect | undefined {
  if (fact?.kind === 'visible' || fact?.kind === 'derived') return fact.frame;
  if (fact?.kind === 'absent' || fact?.kind === 'tree-rejected' || (fact?.kind === 'visibility-only' && !fact.visible)) return undefined;
  let left = Infinity;
  let right = -Infinity;
  let top = Infinity;
  let bottom = -Infinity;
  let found = false;
  for (let i = 0; i < nodes.length; i += 1) {
    const node = nodes[i]!;
    const rect = node.rect;
    if (rect === undefined || rect.width <= 0 || rect.height <= 0 || node.visibleToUser === false) continue;
    if (node.identifier !== 'SystemInputAssistantView' && !typeInfoOf(node).isKeyboard) continue;
    found = true;
    if (rect.x < left) left = rect.x;
    const r = rect.x + rect.width;
    if (r > right) right = r;
    if (rect.y < top) top = rect.y;
    const b = rect.y + rect.height;
    if (b > bottom) bottom = b;
  }
  if (!found) return undefined;
  const screenHeight = (viewport ?? viewportOf(nodes))?.height ?? 0;
  if (screenHeight > bottom) bottom = screenHeight;
  return { x: left, y: top, width: right - left, height: bottom - top };
}

/** Kinds that span the screen and hold everything else. */
export const SCREEN_KINDS: ReadonlySet<string> = new Set(['application', 'app', 'window']);

/**
 * The role descriptions React Native writes into an iOS view's accessibility
 * value for the roles UIKit has no trait for, onto the contract role each
 * stands for. Fabric (`RCTViewComponentView.mm`) writes `checkbox` and
 * `radio button`; Paper (`RCTView.m`) writes the whole list.
 */
const REACT_NATIVE_ROLE_DESCRIPTIONS: Readonly<Record<string, string>> = {
  alert: 'alert',
  checkbox: 'checkbox',
  'combo box': 'combobox',
  menu: 'menu',
  'menu bar': 'menubar',
  'menu item': 'menuitem',
  'progress bar': 'progressbar',
  'radio button': 'radio',
  'radio group': 'radiogroup',
  'scroll bar': 'scrollbar',
  'spin button': 'spinbutton',
  switch: 'switch',
  tab: 'tab',
  'tab list': 'tablist',
  timer: 'timer',
  'tool bar': 'toolbar',
};

/** The state words React Native writes after the role description, and the state each one sets. */
const REACT_NATIVE_STATE_WORDS: Readonly<Record<string, { readonly checked?: boolean; readonly expanded?: boolean }>> = {
  checked: { checked: true },
  unchecked: { checked: false },
  expanded: { expanded: true },
  collapsed: { expanded: false },
};

/** State words with no contract state (`mixed`, `busy`): kept in the value, so they still read. */
const REACT_NATIVE_LOOSE_STATE_WORDS = new Set(['mixed', 'busy']);

/** What React Native spelled into an iOS accessibility value. */
interface ReactNativeValue {
  readonly role: string;
  readonly states: { readonly checked?: boolean; readonly expanded?: boolean };
  /** The value proper, after the role and state words; undefined when nothing follows them. */
  readonly value: string | undefined;
}

/**
 * React Native has no UIKit trait for `checkbox`, `radio`, and the other
 * roles above, so on iOS it spells the role and the checked or expanded
 * state into the view's accessibility value, comma-separated and before any
 * value the app set: `checkbox, unchecked`, `radio button, checked`. XCTest
 * then reports an `Other` whose value says what it is. This reads that
 * shape back: the role from the leading description, the states from the
 * words after it, and what follows as the value proper. Undefined for a
 * value that does not start with a description, which is every other value.
 */
function reactNativeValue(value: string | undefined): ReactNativeValue | undefined {
  if (value === undefined) return undefined;
  const comma = value.indexOf(', ');
  const first = comma === -1 ? value : value.slice(0, comma);
  const role = REACT_NATIVE_ROLE_DESCRIPTIONS[first.toLowerCase()];
  if (role === undefined) return undefined;
  if (comma === -1) return { role, states: {}, value: undefined };
  const parts = value.split(', ');
  const states: { checked?: boolean; expanded?: boolean } = {};
  const rest: string[] = [];
  let position = 1;
  for (; position < parts.length; position += 1) {
    const word = parts[position]?.toLowerCase() ?? '';
    const state = REACT_NATIVE_STATE_WORDS[word];
    if (state !== undefined) {
      Object.assign(states, state);
      continue;
    }
    if (REACT_NATIVE_LOOSE_STATE_WORDS.has(word)) {
      rest.push(parts[position] as string);
      continue;
    }
    break;
  }
  for (; position < parts.length; position += 1) rest.push(parts[position] as string);
  return { role, states, value: rest.length === 0 ? undefined : rest.join(', ') };
}

/**
 * Android view classes onto the role vocabulary, keyed by the simple class
 * name in kebab case. A `TextView` is static text here where an iOS
 * `TextView` is an editor, which is why the two platforms keep separate maps.
 */
const ANDROID_ROLE_MAP: Readonly<Record<string, string>> = {
  'text-view': 'text',
  'edit-text': 'textbox',
  'auto-complete-text-view': 'textbox',
  'text-input-edit-text': 'textbox',
  'search-view': 'textbox',
  button: 'button',
  'image-button': 'button',
  'material-button': 'button',
  'image-view': 'image',
  switch: 'switch',
  'switch-compat': 'switch',
  'switch-material': 'switch',
  'toggle-button': 'switch',
  'check-box': 'checkbox',
  'material-check-box': 'checkbox',
  'radio-button': 'radio',
  'seek-bar': 'slider',
  slider: 'slider',
  spinner: 'combobox',
  'progress-bar': 'progressbar',
  'radio-group': 'radiogroup',
  'number-picker': 'spinbutton',
  toolbar: 'toolbar',
  'tab-layout': 'tablist',
  'tab-widget': 'tablist',
  'bottom-navigation-view': 'tablist',
  'tab-layout$tab-view': 'tab',
  'bottom-navigation-item-view': 'tab',
  'web-view': 'document',
  'recycler-view': 'list',
  'list-view': 'list',
  // React Native's `FlatList` and any view with `accessibilityRole="list"`.
  'abs-list-view': 'list',
  'grid-view': 'list',
  'scroll-view': 'group',
  'view-group': 'group',
  view: 'group',
  'compose-view': 'group',
  'view-factory-holder': 'group',
  'card-view': 'group',
};

/** Identifier suffixes of the view that carries an Android screen's title. */
const ANDROID_TITLE_IDS = [':id/collapsing_toolbar', ':id/action_bar', ':id/toolbar'];

interface TypeInfo {
  readonly kind: string;
  readonly classAttr: string | undefined;
  readonly android: boolean;
  readonly iosRole: string | undefined;
  readonly androidRole: string | undefined;
  readonly isButton: boolean;
  readonly isOther: boolean;
  readonly isStaticText: boolean;
  readonly isKeyboard: boolean;
  readonly isKeyboardRoot: boolean;
  readonly isWindow: boolean;
  readonly isScreen: boolean;
  readonly isSecure: boolean;
  readonly isStatusIcon: boolean;
}

const EMPTY_TYPE_INFO: TypeInfo = {
  kind: '',
  classAttr: undefined,
  android: false,
  iosRole: undefined,
  androidRole: undefined,
  isButton: false,
  isOther: false,
  isStaticText: false,
  isKeyboard: false,
  isKeyboardRoot: false,
  isWindow: false,
  isScreen: false,
  isSecure: false,
  isStatusIcon: false,
};

const TYPE_CACHE_LIMIT = 2048;
const typeInfoCache: Record<string, TypeInfo | undefined> = Object.create(null) as Record<string, TypeInfo | undefined>;
let typeInfoCacheSize = 0;

/** An element type without the `XCUIElementType` prefix a WebDriver-backed iOS snapshot may carry. */
function stripXcuiPrefix(type: string): string {
  if (type.startsWith('XCUIElementType') && type.length > 15) {
    const next = type.charCodeAt(15);
    if (next >= 65 && next <= 90) return type.slice(15);
  }
  return type;
}

/** One element-type spelling for `NavigationBar`, `XCUIElementTypeNavigationBar`, `navigation-bar`, and `android.widget.NavigationBar` alike. */
function getTypeInfo(type: string): TypeInfo {
  if (type === '') return EMPTY_TYPE_INFO;
  const cached = typeInfoCache[type];
  if (cached !== undefined) return cached;
  const dot = type.lastIndexOf('.');
  const android = dot !== -1;
  const classAttr = nonEmpty(stripXcuiPrefix(type));
  const simple = android ? stripXcuiPrefix(type.slice(dot + 1)) : stripXcuiPrefix(type);
  const kind = simple
    .replaceAll(/([a-z0-9])([A-Z])/g, '$1-$2')
    .replaceAll(/[\s_]+/g, '-')
    .toLowerCase();
  const info: TypeInfo = {
    kind,
    classAttr,
    android,
    iosRole: kind === '' ? undefined : (ROLE_MAP[kind] ?? kind),
    androidRole: kind === '' ? undefined : (ANDROID_ROLE_MAP[kind] ?? (kind.endsWith('layout') ? 'group' : kind)),
    isButton: kind === 'button',
    isOther: kind === 'other',
    isStaticText: kind === 'static-text',
    isKeyboard: KEYBOARD_KINDS.has(kind),
    isKeyboardRoot: kind === 'keyboard',
    isWindow: kind === 'window',
    isScreen: SCREEN_KINDS.has(kind),
    isSecure: SECURE_KINDS.has(kind),
    isStatusIcon: STATUS_ICON_KINDS.has(kind),
  };
  if (typeInfoCacheSize < TYPE_CACHE_LIMIT) {
    typeInfoCache[type] = info;
    typeInfoCacheSize += 1;
  }
  return info;
}

/**
 * Platform element type metadata for one raw node: XCTest sends
 * `NavigationBar` and `StaticText` (`XCUIElementTypeNavigationBar` over
 * WebDriver), Android sends `android.widget.TextView`; all read as one
 * vocabulary here, the class and package prefixes dropped. `role` is the
 * fallback some platforms send instead.
 */
function typeInfoOf(raw: RawNode): TypeInfo {
  const type = raw.type ?? raw.role;
  return type === undefined || type === '' ? EMPTY_TYPE_INFO : getTypeInfo(type);
}

/** iOS containers whose button children a browser would call tabs. */
const TAB_CONTAINER_KINDS = new Set(['tab-bar', 'segmented-control']);

/**
 * Contract role for one platform element type. XCTest reports the items of a
 * tab bar or segmented control as plain buttons; the parent says what they
 * are, so a `tablist` scope finds its `tab` children as it does on the web.
 */
function roleOf(info: TypeInfo, android: boolean, parent: ProjectedNode | undefined): string | undefined {
  if (android) return info.androidRole;
  if (info.isButton) {
    const parentKind = containerKind(parent);
    if (parentKind !== undefined && TAB_CONTAINER_KINDS.has(parentKind)) return 'tab';
  }
  return info.iosRole;
}

/**
 * The kind of the nearest ancestor that is not an `Other` wrapper. XCTest can
 * nest a tab bar's buttons in one, as it does for the whole app after a
 * document picker closes, and the tab bar still says what they are.
 */
function containerKind(parent: ProjectedNode | undefined): string | undefined {
  let node = parent;
  while (node !== undefined && node.kind === 'other') node = node.parent;
  return node?.kind;
}

/**
 * The role an app declared beside the platform's class: Android's heading
 * flag (React Native's `accessibilityRole="header"`), else the localized role
 * description React Native writes for the roles Android has no class for
 * (`Tab`, `Tab List`, `Radio Group`), read through the words it spells into
 * an iOS value. Undefined when neither names a contract role.
 *
 * `Link` is not among those words: iOS reports a link as a `Link` element,
 * which is a `link` already. On Android a `Link`-described node is a `link`
 * unless it only echoes its link span ({@link echoedLinks}).
 */
function describedRole(source: RawNode, echoesLink: boolean): string | undefined {
  if (source.heading === true) return 'heading';
  if (source.roleDescription === undefined) return undefined;
  const lowered = source.roleDescription.toLowerCase();
  if (lowered === 'link') return echoesLink ? undefined : 'link';
  return REACT_NATIVE_ROLE_DESCRIPTIONS[lowered];
}

/** Whether React Native described a node as a `Link` (`role="link"`). */
function describesLink(node: RawNode): boolean {
  const desc = node.roleDescription;
  return desc !== undefined && (desc === 'Link' || desc === 'link' || desc.toLowerCase() === 'link');
}

/**
 * The link spans that echo the `Text` they sit in, each with that `Text`'s
 * position. Before React Native 0.84, a `Text` with `role="link"`
 * (expo-router's `Link`) holds a virtual `Button` child for its link span,
 * described as a `Link` and named by the span's text. A tap on the text lands on
 * that button, so the button is the link and the text keeps its class role,
 * also when an `accessibilityLabel` gives the text a different name.
 */
function echoedLinks(
  raw: readonly RawNode[],
  parents: Int32Array,
): { readonly echoes: Map<number, number>; readonly echoedTexts: Set<number> } | undefined {
  let echoes: Map<number, number> | undefined;
  let echoedTexts: Set<number> | undefined;
  for (let position = 0; position < raw.length; position += 1) {
    const node = raw[position]!;
    if (node.roleDescription === undefined) continue;
    const parent = parents[position]!;
    if (parent === -1 || !describesLink(node) || !typeInfoOf(node).isButton) continue;
    const text = raw[parent]!;
    const name = rawName(node);
    if (name !== undefined && describesLink(text) && nonEmpty(text.label) === name) {
      echoes ??= new Map<number, number>();
      echoedTexts ??= new Set<number>();
      echoes.set(position, parent);
      echoedTexts.add(parent);
    }
  }
  return echoes === undefined ? undefined : { echoes, echoedTexts: echoedTexts! };
}

/** The name an Android node goes by: its content description, else its label. */
function rawName(node: RawNode): string | undefined {
  return nonEmpty(node.contentDescription) ?? nonEmpty(node.label);
}

/**
 * Whether a field is empty and showing its hint, whose text the platform
 * reports as the value. UIAutomator flags it with `hintShowing`. XCTest has
 * no flag: an empty iOS field reports its placeholder as its value, so a
 * value equal to the placeholder reads as empty, the same test agent-device's
 * runner makes. A field holding exactly its placeholder text reads empty too;
 * the snapshot cannot tell the two apart.
 */
function showsHint(source: RawNode, android: boolean, editable: boolean): boolean {
  if (source.hintShowing === true) return true;
  if (android || !editable) return false;
  const placeholder = source.placeholder?.trim();
  return placeholder !== undefined && placeholder !== '' && source.value?.trim() === placeholder;
}

/**
 * The placeholder an empty iOS field folds into its label, with the child
 * that draws it. Compose Multiplatform reports no placeholder: it draws one
 * as a text inside the field and appends that text to the field's label, so
 * an empty "Name" field with the example "Ada Lovelace" reads
 * `"Name, Ada Lovelace"` over one `StaticText` child. Undefined unless the
 * field's only child is that text and the field has a label of its own.
 */
function foldedPlaceholder(
  source: RawNode,
  firstChild: Int32Array,
  nextSibling: Int32Array,
  position: number,
  raw: readonly RawNode[],
): { label: string; placeholder: string; child: number } | undefined {
  const child = firstChild[position]!;
  if (child === -1 || nextSibling[child] !== -1) return undefined;
  if (firstChild[child] !== -1) return undefined;
  const text = raw[child]!;
  const placeholder = nonEmpty(text.label);
  const label = source.label;
  if (placeholder === undefined || label === undefined || !typeInfoOf(text).isStaticText) return undefined;
  if (!label.endsWith(`, ${placeholder}`) || label.length === placeholder.length + 2) return undefined;
  return { label: label.slice(0, -(placeholder.length + 2)), placeholder, child };
}

/** The string itself, or undefined for an absent or empty one. */
function nonEmpty(value: string | undefined): string | undefined {
  return value === undefined || value === '' ? undefined : value;
}

/**
 * What `getAttribute` reads on a device node, under the names an Appium
 * suite asks for:
 * - `label`: the accessibility label, as Detox defines it. On iOS the label;
 *   on Android the content description, else the node's text. An Android
 *   field showing only its hint has no `text` key and gets no `label`. An
 *   empty described field has `text: ""` and keeps `label` and `content-desc`.
 * - `resource-id`: the test id (Android resource id, iOS accessibility identifier).
 * - `class`: the Android class, or the iOS element type without its
 *   `XCUIElementType` prefix. Also the tag name.
 * - `content-desc`: Android only.
 * - `placeholder`.
 *
 * Undefined when the node carries none of them.
 */
function nodeAttributes(
  source: RawNode,
  android: boolean,
  classAttr: string | undefined,
  identifier: string | undefined,
  placeholder: string | undefined,
): Record<string, string> | undefined {
  let contentDescription: string | undefined;
  let labelAttr: string | undefined;
  if (android) {
    contentDescription = nonEmpty(source.contentDescription) ?? (source.text === '' ? nonEmpty(source.label) : undefined);
    labelAttr = contentDescription ?? (source.hintShowing === true ? undefined : nonEmpty(source.label));
  } else {
    labelAttr = nonEmpty(source.label);
  }
  if (
    labelAttr === undefined &&
    identifier === undefined &&
    classAttr === undefined &&
    contentDescription === undefined &&
    placeholder === undefined
  ) {
    return undefined;
  }
  const attrs: Record<string, string> = {};
  if (labelAttr !== undefined) attrs.label = labelAttr;
  if (identifier !== undefined) attrs['resource-id'] = identifier;
  if (classAttr !== undefined) attrs.class = classAttr;
  if (contentDescription !== undefined) attrs['content-desc'] = contentDescription;
  if (placeholder !== undefined) attrs.placeholder = placeholder;
  return attrs;
}



/**
 * A text field's read-only state, where the platform says whether it takes
 * text: Android's `TextView.isTextEditable()`. iOS has no such fact:
 * agent-device fills in `editable: true` for every text field and text view
 * from its element type, so an iOS node carries no state rather than call a
 * read-only text view editable. agent-device leaves the flag out where it does
 * not know, and so does the node. A combobox is editable only when the
 * platform says it takes text; a picker that takes none is not read-only, so
 * it gets no state.
 */
function readOnlyValue(role: string | undefined, editable: boolean | undefined, android: boolean): boolean | undefined {
  if (!android || editable === undefined) return undefined;
  if (role === 'combobox') return editable ? false : undefined;
  if (role !== 'textbox' && role !== 'searchbox') return undefined;
  return !editable;
}

function checkedOf(role: string | undefined, value: string | undefined): boolean | undefined {
  if (role === undefined || !CHECKABLE_ROLES.has(role) || value === undefined) return undefined;
  const lowered = value.trim().toLowerCase();
  if (CHECKED_VALUES.has(lowered)) return true;
  if (UNCHECKED_VALUES.has(lowered)) return false;
  return undefined;
}



/**
 * Parent position of every raw node (`-1` for a root). `parentIndex` is
 * authoritative when it names a node in the list; otherwise `depth`
 * reconstructs nesting from the document order agent-device emits; a node
 * with neither is a root.
 */
let scratchParents = new Int32Array(256);
let scratchFirstChild = new Int32Array(256);
let scratchLastChild = new Int32Array(256);
let scratchNextSibling = new Int32Array(256);
let scratchInUse = false;

function acquireScratch(n: number): {
  parents: Int32Array;
  firstChild: Int32Array;
  lastChild: Int32Array;
  nextSibling: Int32Array;
  shared: boolean;
} {
  if (scratchInUse) {
    return {
      parents: new Int32Array(n),
      firstChild: new Int32Array(n),
      lastChild: new Int32Array(n),
      nextSibling: new Int32Array(n),
      shared: false,
    };
  }
  scratchInUse = true;
  if (scratchParents.length < n) {
    const size = Math.max(n, scratchParents.length * 2);
    scratchParents = new Int32Array(size);
    scratchFirstChild = new Int32Array(size);
    scratchLastChild = new Int32Array(size);
    scratchNextSibling = new Int32Array(size);
  }
  return {
    parents: scratchParents,
    firstChild: scratchFirstChild,
    lastChild: scratchLastChild,
    nextSibling: scratchNextSibling,
    shared: true,
  };
}

/**
 * Parent position of every raw node (`-1` for a root). `parentIndex` is
 * authoritative when it names a node in the list; otherwise `depth`
 * reconstructs nesting from the document order agent-device emits; a node
 * with neither is a root.
 */
function fillTreeStructure(
  raw: readonly RawNode[],
  parents: Int32Array,
  firstChild: Int32Array,
  lastChild: Int32Array,
  nextSibling: Int32Array,
  roots: number[],
): boolean {
  const n = raw.length;
  let hasRoleDescription = false;
  let byIndex: Map<number, number> | undefined;
  const lastAtDepth: number[] = [];
  for (let position = 0; position < n; position += 1) {
    firstChild[position] = -1;
    lastChild[position] = -1;
    nextSibling[position] = -1;
    const node = raw[position]!;
    if (node.roleDescription !== undefined) hasRoleDescription = true;
    const idx = node.index;
    if (typeof idx === 'number') {
      if (byIndex !== undefined) {
        byIndex.set(idx, position);
      } else if (idx !== position) {
        byIndex = new Map<number, number>();
        for (let k = 0; k < position; k += 1) {
          const prevIdx = raw[k]!.index;
          if (typeof prevIdx === 'number') byIndex.set(prevIdx, k);
        }
        byIndex.set(idx, position);
      }
    }
    let parent = -1;
    const pIdx = node.parentIndex;
    if (typeof pIdx === 'number' && pIdx >= 0) {
      let resolved: number | undefined;
      if (byIndex !== undefined) {
        resolved = byIndex.get(pIdx);
      } else if (pIdx < position && raw[pIdx]!.index === pIdx) {
        resolved = pIdx;
      }
      if (resolved !== undefined && resolved < position) parent = resolved;
    }
    const depth = node.depth;
    if (parent === -1 && typeof depth === 'number' && depth > 0) {
      const atDepth = lastAtDepth[depth - 1];
      if (atDepth !== undefined) parent = atDepth;
    }
    if (typeof depth === 'number') {
      lastAtDepth[depth] = position;
      lastAtDepth.length = depth + 1;
    }
    parents[position] = parent;
    if (parent === -1) {
      roots.push(position);
    } else {
      const prev = lastChild[parent]!;
      if (prev === -1) firstChild[parent] = position;
      else nextSibling[prev] = position;
      lastChild[parent] = position;
    }
  }
  return hasRoleDescription;
}

/** The package that owns Android's system bars, and the share of the screen a bar stays under. */
const SYSTEM_UI_PACKAGE = 'com.android.systemui';
const SYSTEM_BAR_MAX_SHARE = 0.25;
const SYSTEM_BAR_MIN_WIDTH_SHARE = 0.9;
/** The screen edge band a status icon sits in, and the width share it stays under. */
const STATUS_ICON_BAND_SHARE = 0.08;
const STATUS_ICON_MAX_WIDTH_SHARE = 0.5;
/** The classes a status icon is built from: it shows, and offers nothing to act on. */
const STATUS_ICON_KINDS: ReadonlySet<string> = new Set(['text-view', 'image-view', 'frame-layout', 'linear-layout', 'view', 'view-group']);

/**
 * Whether a top-level element is one of Android's system bars: the status
 * bar along the top edge (clock, signal, battery) or the three-button
 * navigation bar along the bottom, each a window of `com.android.systemui`.
 * Neither belongs to the app under test, and what they show follows the
 * device's clock and radio: an end anchor on "T-Mobile, three bars" handed
 * every replay of a recording off to the model once the emulator read
 * "signal full". The notification shade, quick settings, and a system dialog
 * are systemui windows too, but they cover the screen instead of hugging an
 * edge, and stay. So does a heads-up notification or any other compact
 * systemui popup: a bar spans the screen edge to edge, a popup sits inset
 * from the sides, and its controls are worth acting on.
 *
 * agent-device 0.21.15 reports the status bar's icons (clock, signal,
 * battery, a notification icon) as top-level nodes of their own rather than
 * children of one bar, so a narrow systemui node lying wholly inside the edge
 * band, built only of text, images, and layouts, is the bar too. A popup is
 * wide or holds a control, and stays.
 */
function isSystemBar(node: RawNode, screen: ViewportSize | undefined, displayOnly: () => boolean): boolean {
  if (node.bundleId !== SYSTEM_UI_PACKAGE || node.rect === undefined || screen === undefined) return false;
  const { y, width, height } = node.rect;
  const band = screen.height * STATUS_ICON_BAND_SHARE;
  const inEdgeBand = y + height <= band || y >= screen.height - band;
  if (inEdgeBand && width < screen.width * STATUS_ICON_MAX_WIDTH_SHARE && displayOnly()) return true;
  if (height >= screen.height * SYSTEM_BAR_MAX_SHARE || width < screen.width * SYSTEM_BAR_MIN_WIDTH_SHARE) return false;
  return y <= 0 || y + height >= screen.height;
}

/**
 * Whether the soft keyboard draws over the point a touch on `rect` aims at,
 * its centre: the keyboard sits above every app window, so a touch there
 * lands on a key, and the user sees the keyboard, not the node.
 */
function underKeyboard(rect: Rect | undefined, keyboard: Rect | undefined): boolean {
  if (rect === undefined || keyboard === undefined) return false;
  const x = rect.x + rect.width / 2;
  const y = rect.y + rect.height / 2;
  return x >= keyboard.x && x <= keyboard.x + keyboard.width && y >= keyboard.y && y <= keyboard.y + keyboard.height;
}

type MutableSemanticNode = { -readonly [K in keyof SemanticNode]: SemanticNode[K] };
type MutableStates = { -readonly [K in keyof NonNullable<SemanticNode['states']>]: NonNullable<SemanticNode['states']>[K] };

/**
 * Projects one snapshot. `mintId` is called once per node in document order,
 * so the surface's id space stays unique across observations. `viewport` is
 * the one agent-device published with the snapshot; a producer that measured
 * none leaves it to `viewportOf`. Android's system bars are left out with
 * their children, see `isSystemBar`.
 *
 * `keyboard` is the band the soft keyboard covers. A node the keyboard draws
 * over is hidden, as one scrolled off screen is: its centre is in the band
 * and none of its children shows. Exempt are the keyboard's own nodes (see
 * `keyboardSide`) and the focused node, the field the keyboard types into:
 * the platform keeps it above the keyboard, and on iOS its reported frame can
 * lag behind where it moved to.
 */
interface ProjectContext {
  readonly raw: readonly RawNode[];
  readonly firstChild: Int32Array;
  readonly nextSibling: Int32Array;
  readonly keyboardBandRect: Rect | undefined;
  readonly keyboard: Set<number> | undefined;
  readonly echoes: Map<number, number> | undefined;
  readonly echoedTexts: Set<number> | undefined;
  readonly index: ProjectedNode[];
  readonly mintId: () => string;
}

function isTextInputRole(role: string | undefined): boolean {
  return role === 'textbox' || role === 'searchbox' || role === 'combobox';
}

function buildProjectedNode(
  ctx: ProjectContext,
  position: number,
  parent: ProjectedNode | undefined,
  parentOnKeyboard: boolean,
): SemanticNode {
  const raw = ctx.raw;
  const firstChild = ctx.firstChild;
  const nextSibling = ctx.nextSibling;
  const source = raw[position]!;
  const id = ctx.mintId();
  const rawType = source.type;
  const typeInfo = rawType !== undefined && rawType !== '' ? getTypeInfo(rawType) : undefined;
  const info = typeInfo ?? (source.role !== undefined && source.role !== '' ? getTypeInfo(source.role) : EMPTY_TYPE_INFO);
  const kind = info.kind;
  const keyboard = ctx.keyboard;
  const onKeyboard =
    parentOnKeyboard ||
    (keyboard !== undefined && keyboard.has(position)) ||
    source.keyboardOwned === true ||
    source.identifier === 'SystemInputAssistantView' ||
    info.isKeyboard;
  const android = typeInfo !== undefined && typeInfo.android;
  // The role React Native spelled into the value outranks the platform's
  // `Other`: it is the role the app declared, and iOS had no trait for it.
  // Only an `Other` carries that encoding; a native control's value is its own.
  const spelled = android || !info.isOther || source.value === undefined ? undefined : reactNativeValue(source.value);
  let baseRole: string | undefined;
  if (spelled !== undefined) {
    baseRole = spelled.role;
  } else if (source.heading === true || source.roleDescription !== undefined) {
    const echoedTexts = ctx.echoedTexts;
    baseRole =
      describedRole(source, echoedTexts !== undefined && echoedTexts.has(position)) ?? roleOf(info, android, parent);
  } else {
    baseRole = roleOf(info, android, parent);
  }
  const role = source.editable === true ? (isTextInputRole(baseRole) ? baseRole : 'textbox') : baseRole;
  const editable = source.editable === true || isTextInputRole(role);
  const showingHint = source.hintShowing === true || (!android && editable && showsHint(source, android, editable));
  const value = showingHint ? '' : spelled === undefined ? source.value : spelled.value;
  // iOS names a secure field by class; UIAutomator flags a password
  // `EditText` by attribute, the class being the plain one.
  const secure = info.isSecure || source.password === true;
  const checked =
    spelled?.states.checked ??
    source.checked ??
    (value !== undefined && (role === 'switch' || role === 'checkbox') ? checkedOf(role, value) : undefined);
  const identifier = source.identifier !== undefined && source.identifier !== '' ? source.identifier : undefined;
  const rawPlaceholder = source.placeholder !== undefined && source.placeholder !== '' ? source.placeholder : undefined;
  const blank = editable && !secure && (value === undefined || value === '') && rawPlaceholder === undefined;
  const folded = !android && blank ? foldedPlaceholder(source, firstChild, nextSibling, position, raw) : undefined;
  const label = folded === undefined ? (source.label !== undefined && source.label !== '' ? source.label : undefined) : folded.label;
  const name = source.contentDescription !== undefined && source.contentDescription !== '' ? source.contentDescription : label;
  const placeholder = folded !== undefined ? folded.placeholder : rawPlaceholder;
  const attributes = nodeAttributes(source, android, typeInfo?.classAttr, identifier, placeholder);

  const node: MutableSemanticNode = { ref: { id, revision: '' } };
  if (role !== undefined) node.role = role;
  // A device label is the node's visible text and, unless the platform
  // carries an accessible name beside it, its name too: Android names a
  // node by its text and reports the content description an app set
  // beside visible text separately, so a labeled text view or a filled
  // field answers `getByLabel` by that description and `getByText` by
  // what it shows. The model rendering elides `text` whenever it equals `name`.
  if (name !== undefined) node.name = name;
  if (label !== undefined) node.text = label;
  // A secure field's value is never observed; the tree carries that it is
  // secure, not what it holds. Android echoes a text view's label as its
  // value, which would render every line twice, so that echo is dropped;
  // a field keeps a value equal to its label, since iOS names an
  // unlabeled field by its text and the value is what a test reads.
  if (!secure && value !== undefined && value !== '' && !(android && !editable && value === source.label)) {
    node.value = value;
  }
  if (secure) node.inputPurpose = 'password';

  const rawRef = source.ref;
  const entry: ProjectedNode = {
    id,
    ref: rawRef === undefined ? '' : rawRef.charCodeAt(0) === 64 ? rawRef.slice(1) : rawRef,
    kind,
    raw: source,
    parent,
    node,
  };
  ctx.index.push(entry);

  const foldedChild = folded === undefined ? -1 : folded.child;
  let childNodes: SemanticNode[] | undefined;
  let allChildrenHidden = true;
  for (let child = firstChild[position]!; child !== -1; child = nextSibling[child]!) {
    if (child === foldedChild) continue;
    const built = buildProjectedNode(ctx, child, entry, onKeyboard);
    if (childNodes === undefined) childNodes = [built];
    else childNodes.push(built);
    if (built.states?.hidden !== true) allChildrenHidden = false;
  }

  const keyboardBandRect = ctx.keyboardBandRect;
  const covered =
    keyboardBandRect !== undefined &&
    !onKeyboard &&
    source.focused !== true &&
    allChildrenHidden &&
    underKeyboard(source.rect, keyboardBandRect);
  // An echoing link span takes the disabled state of its `Text`, which
  // React Native sets on the `Text` alone.
  const echoes = ctx.echoes;
  const echoedText = echoes !== undefined ? echoes.get(position) : undefined;
  const disabled = source.enabled === false || (echoedText !== undefined && raw[echoedText]!.enabled === false);
  const hidden = source.visibleToUser === false || covered;
  const expanded = spelled?.states.expanded;
  const readOnly = android && source.editable !== undefined ? readOnlyValue(role, source.editable, true) : undefined;

  if (
    disabled ||
    source.selected === true ||
    source.focused === true ||
    hidden ||
    secure ||
    checked !== undefined ||
    expanded !== undefined ||
    readOnly !== undefined
  ) {
    const states: MutableStates = {};
    if (disabled) states.disabled = true;
    if (source.selected === true) states.selected = true;
    if (source.focused === true) states.focused = true;
    if (hidden) states.hidden = true;
    if (secure) states.secure = true;
    if (checked !== undefined) states.checked = checked;
    if (expanded !== undefined) states.expanded = expanded;
    if (readOnly !== undefined) states.readonly = readOnly;
    node.states = states;
  }
  if (attributes !== undefined) node.attributes = attributes;
  // The accessibility identifier (iOS) or resource id (Android) is the node's test id.
  if (identifier !== undefined) node.testId = identifier;
  const rect = source.rect;
  if (rect !== undefined) node.rect = { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
  // Structural hint for tuned replay policies: an identifier survives relabeling; a label does not anchor.
  if (identifier !== undefined) node.selector = `id=${quoteTerm(identifier)}`;
  if (childNodes !== undefined) node.children = childNodes;

  return node;
}

/** Whether every node from `position` down is a class that only shows (`STATUS_ICON_KINDS`). */
function isDisplayOnlySubtree(
  raw: readonly RawNode[],
  firstChild: Int32Array,
  nextSibling: Int32Array,
  position: number,
): boolean {
  const node = raw[position]!;
  if (node.editable === true || !getTypeInfo(node.type ?? '').isStatusIcon) return false;
  for (let child = firstChild[position]!; child !== -1; child = nextSibling[child]!) {
    if (!isDisplayOnlySubtree(raw, firstChild, nextSibling, child)) return false;
  }
  return true;
}

export function projectSnapshot(
  raw: readonly RawNode[],
  options: {
    readonly mintId: () => string;
    readonly viewport?: ViewportSize | undefined;
    readonly refsGeneration?: number | undefined;
    readonly keyboard?: Rect | undefined;
  },
): ProjectedSnapshot {
  const n = raw.length;
  const viewport = options.viewport ?? viewportOf(raw);
  const scratch = acquireScratch(n);
  const { parents, firstChild, lastChild, nextSibling } = scratch;
  try {
    const roots: number[] = [];
    const hasRoleDescription = fillTreeStructure(raw, parents, firstChild, lastChild, nextSibling, roots);
    const echoInfo = hasRoleDescription ? echoedLinks(raw, parents) : undefined;
    const keyboardBandRect = options.keyboard;
    const keyboard =
      keyboardBandRect === undefined ? undefined : keyboardSide(raw, parents, roots, firstChild, nextSibling, keyboardBandRect);
    const index: ProjectedNode[] = [];
    const ctx: ProjectContext = {
      raw,
      firstChild,
      nextSibling,
      keyboardBandRect,
      keyboard,
      echoes: echoInfo?.echoes,
      echoedTexts: echoInfo?.echoedTexts,
      index,
      mintId: options.mintId,
    };

    const rootNodes: SemanticNode[] = [];
    for (let i = 0; i < roots.length; i += 1) {
      const position = roots[i]!;
      const rootRaw = raw[position]!;
      if (
        rootRaw.bundleId !== SYSTEM_UI_PACKAGE ||
        !isSystemBar(rootRaw, viewport, () => isDisplayOnlySubtree(raw, firstChild, nextSibling, position))
      ) {
        rootNodes.push(buildProjectedNode(ctx, position, undefined, false));
      }
    }
    return { roots: rootNodes, index, viewport, refsGeneration: options.refsGeneration };
  } finally {
    if (scratch.shared) scratchInUse = false;
  }
}

/**
 * The positions whose subtrees belong to the keyboard, beyond the keyboard
 * element itself: the window that holds it, and the nodes after it under
 * the same parent that lie inside the band. Both platforms put the
 * keyboard's dock (the globe and dictation buttons) and suggestion bar there,
 * outside the keyboard element, and agent-device marks them `keyboardOwned`
 * only on some captures. A later sibling that starts above the band is app
 * content, not dock: XCTest lists the keyboard either before the app or after
 * it, so document order alone cannot say which side of the keyboard a node
 * is on.
 */
function keyboardSide(
  raw: readonly RawNode[],
  parents: Int32Array,
  roots: readonly number[],
  firstChild: Int32Array,
  nextSibling: Int32Array,
  band: Rect,
): Set<number> | undefined {
  let side: Set<number> | undefined;
  for (let position = 0; position < raw.length; position += 1) {
    if (!typeInfoOf(raw[position]!).isKeyboardRoot) continue;
    side ??= new Set<number>();
    const parent = parents[position]!;
    if (parent === -1) {
      for (let i = 0; i < roots.length; i += 1) {
        const sibling = roots[i]!;
        const rect = raw[sibling]!.rect;
        if (sibling > position && rect !== undefined && rect.y >= band.y) side.add(sibling);
      }
    } else {
      for (let sibling = firstChild[parent]!; sibling !== -1; sibling = nextSibling[sibling]!) {
        const rect = raw[sibling]!.rect;
        if (sibling > position && rect !== undefined && rect.y >= band.y) side.add(sibling);
      }
    }
    for (let ancestor = parent; ancestor !== -1; ancestor = parents[ancestor]!) {
      if (typeInfoOf(raw[ancestor]!).isWindow) {
        side.add(ancestor);
        break;
      }
    }
  }
  return side;
}

/** Quotes one selector term value the way agent-device's parser reads it back. */
function quoteTerm(value: string): string {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code <= 32 || code === 34 || code >= 127) {
      return /[\s"]/.test(value) ? JSON.stringify(value) : value;
    }
  }
  return value;
}

/**
 * The screen's logical size, read off the application or window node when
 * the platform emits one, else the extent of every rect; undefined for a
 * snapshot with no geometry at all.
 */
export function viewportOf(raw: readonly RawNode[]): ViewportSize | undefined {
  const screen = screenOf(raw);
  if (screen !== undefined) return screen;
  let width = 0;
  let height = 0;
  for (let i = 0; i < raw.length; i += 1) {
    const rect = raw[i]!.rect;
    if (rect === undefined) continue;
    const r = rect.x + rect.width;
    const b = rect.y + rect.height;
    if (r > width) width = r;
    if (b > height) height = b;
  }
  return width > 0 && height > 0 ? { width, height } : undefined;
}

/** The screen's logical size from the largest application or window node; undefined when the tree has none. */
function screenOf(raw: readonly RawNode[]): ViewportSize | undefined {
  // The largest window, not the first: a system bar can be a window too, and
  // a 63-pixel screen would keep every bar as "too tall to be a bar".
  let bestWidth = 0;
  let bestHeight = 0;
  let bestArea = 0;
  for (let i = 0; i < raw.length; i += 1) {
    const node = raw[i]!;
    const rect = node.rect;
    if (rect === undefined || !typeInfoOf(node).isScreen) continue;
    const { width, height } = rect;
    if (width <= 0 || height <= 0) continue;
    const area = width * height;
    if (area > bestArea) {
      bestArea = area;
      bestWidth = width;
      bestHeight = height;
    }
  }
  return bestArea > 0 ? { width: bestWidth, height: bestHeight } : undefined;
}

/**
 * The id of the root node every observation is reported under. It is the
 * same across observations, as the contract requires: `perform(root, swipe)`
 * is the viewport swipe, addressed from an earlier observation.
 */
export const ROOT_ID = 'root';

/**
 * The one root the contract wants over a device's several top-level
 * elements. Its box is the viewport; it carries no name of its own, the
 * foreground app being reported as the snapshot's location.
 */
export function screenRoot(roots: readonly SemanticNode[], viewport: ViewportSize): SemanticNode {
  return {
    ref: { id: ROOT_ID, revision: '' },
    role: 'screen',
    rect: { x: 0, y: 0, width: viewport.width, height: viewport.height },
    ...(roots.length === 0 ? {} : { children: roots }),
  };
}

/**
 * The visible screen's title. On iOS, the navigation bar's identifier when a
 * text inside the bar shows it: UIKit and SwiftUI put the title in both, while
 * the bar's label is the back button on a pushed screen and an untitled
 * screen's identifier is a class name with no such text. On Android, the
 * toolbar's own label, else the first text inside it. A toolbar's resource id
 * is never a title. Undefined when the screen has no title bar, which is the
 * honest answer for a launch screen, a full-screen sheet, or Android's
 * Settings home.
 */
export function screenTitle(snapshot: ProjectedSnapshot): string | undefined {
  const bar =
    snapshot.index.find((entry) => entry.kind === 'navigation-bar') ??
    snapshot.index.find((entry) => ANDROID_TITLE_IDS.some((suffix) => entry.raw.identifier?.endsWith(suffix) === true));
  if (bar === undefined) return undefined;
  // Whitespace is not a title. Trimming stays here: nonEmpty feeds every node's name.
  const textOf = (value: string | undefined): string | undefined => (value === undefined || value.trim() === '' ? undefined : value);
  if (bar.kind === 'navigation-bar') {
    const identifier = textOf(bar.raw.identifier);
    const shown =
      identifier !== undefined &&
      snapshot.index.some((entry) => entry.node.role === 'text' && entry.raw.label === identifier && isWithin(entry, bar));
    return shown ? identifier : undefined;
  }
  const label = textOf(bar.raw.label);
  if (label !== undefined) return label;
  const text = snapshot.index.find((entry) => entry.node.role === 'text' && textOf(entry.raw.label) !== undefined && isWithin(entry, bar));
  return text?.raw.label;
}

/** True when `entry` is a strict descendant of `ancestor`. */
export function isWithin(entry: ProjectedNode, ancestor: ProjectedNode): boolean {
  for (let current = entry.parent; current !== undefined; current = current.parent) {
    if (current === ancestor) return true;
  }
  return false;
}
