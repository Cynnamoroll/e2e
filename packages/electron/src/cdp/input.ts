import { describeKey, type DragPoint, type DragProbe, HtmlDrag, isModifier, KEY_LAYOUT, keyDownParams, keyUpParams, modifiersMask, platformKey, type KeyDescription, type Modifier, type Session } from '@e2e-dev/dom/cdp';

export type MouseButton = 'left' | 'right' | 'middle';

export interface InputTarget {
  readonly session: Session;
}

export interface InputBudget {
  readonly call: { readonly signal: AbortSignal };
  check(): void;
}

function buttonsMask(buttons: ReadonlySet<MouseButton>): number {
  return (buttons.has('left') ? 1 : 0) | (buttons.has('right') ? 2 : 0) | (buttons.has('middle') ? 4 : 0);
}

function pressure(buttons: number): number {
  return buttons === 0 ? 0 : 0.5;
}

export function hasKey(key: string): boolean {
  return KEY_LAYOUT.has(platformKey(key));
}

function addOwner<K>(map: Map<K, Set<InputTarget>>, key: K, target: InputTarget): void {
  const existing = map.get(key);
  if (existing !== undefined) existing.add(target);
  else map.set(key, new Set([target]));
}

function removeOwner<K>(map: Map<K, Set<InputTarget>>, key: K, target: InputTarget): void {
  const owners = map.get(key);
  owners?.delete(target);
  if (owners?.size === 0) map.delete(key);
}

function modifierOf(code: string): Modifier | undefined {
  const key = KEY_LAYOUT.get(code)?.key;
  return key !== undefined && isModifier(key) ? key : undefined;
}

export class HeldInput {
  readonly modifiers = new Map<Modifier, Set<InputTarget>>();
  readonly keys = new Map<string, Set<InputTarget>>();
  readonly buttons = new Map<MouseButton, Set<InputTarget>>();
  dragOwner: Mouse | undefined;
  #lastButton: MouseButton | 'none' = 'none';
  #writes = 0;

  get lastButton(): MouseButton | 'none' {
    return this.#lastButton;
  }

  setLastButton(button: MouseButton | 'none'): number {
    this.#lastButton = button;
    this.#writes += 1;
    return this.#writes;
  }

  isLastWrite(write: number): boolean {
    return this.#writes === write;
  }
}

export class Keyboard {
  private readonly localModifiers = new Set<Modifier>();
  private readonly localKeys = new Set<string>();
  private readonly pinnedModifiers = new Set<Modifier>();
  private cancelDrag: (() => Promise<boolean>) | undefined;
  constructor(
    private readonly target: InputTarget,
    private readonly shared: HeldInput,
  ) {}

  cancelsDrag(cancel: () => Promise<boolean>): void {
    this.cancelDrag = cancel;
  }

  modifiers(): ReadonlySet<Modifier> {
    return new Set<Modifier>([...this.shared.modifiers.keys(), ...this.localModifiers, ...this.pinnedModifiers]);
  }

  holds(modifier: string): boolean {
    const key = platformKey(modifier);
    return isModifier(key) && this.modifiers().has(key);
  }

  pinModifier(modifier: string): void {
    const key = platformKey(modifier);
    if (isModifier(key)) this.pinnedModifiers.add(key);
  }

  unpinModifier(modifier: string): void {
    const key = platformKey(modifier);
    if (isModifier(key)) this.pinnedModifiers.delete(key);
  }

  reset(): void {
    this.localModifiers.clear();
    this.localKeys.clear();
    this.pinnedModifiers.clear();
    for (const modifier of this.shared.modifiers.keys()) removeOwner(this.shared.modifiers, modifier, this.target);
    for (const code of this.shared.keys.keys()) removeOwner(this.shared.keys, code, this.target);
  }

  async down(key: string, options?: { readonly local?: boolean }): Promise<void> {
    const description = this.describe(key);
    if (description.code === 'Escape' && this.cancelDrag !== undefined && await this.cancelDrag()) return;
    const local = options?.local === true;
    const modifier = isModifier(description.key) ? description.key : undefined;
    const autoRepeat = this.shared.keys.has(description.code) || this.localKeys.has(description.code);
    const hadLocalKey = this.localKeys.has(description.code);
    const hadLocalMod = modifier !== undefined && this.localModifiers.has(modifier);
    const hadSharedKey = this.shared.keys.get(description.code)?.has(this.target) === true;
    const hadSharedMod = modifier !== undefined && this.shared.modifiers.get(modifier)?.has(this.target) === true;
    if (local) {
      this.localKeys.add(description.code);
      if (modifier !== undefined) this.localModifiers.add(modifier);
    } else {
      addOwner(this.shared.keys, description.code, this.target);
      if (modifier !== undefined) addOwner(this.shared.modifiers, modifier, this.target);
    }
    const modifiers = this.modifiers();
    try {
      await this.target.session.send('Input.dispatchKeyEvent', keyDownParams(description, modifiers, autoRepeat));
    } catch (error) {
      if (local) {
        if (!hadLocalKey) this.localKeys.delete(description.code);
        if (modifier !== undefined && !hadLocalMod) this.localModifiers.delete(modifier);
      } else {
        if (!hadSharedKey) removeOwner(this.shared.keys, description.code, this.target);
        if (modifier !== undefined && !hadSharedMod) removeOwner(this.shared.modifiers, modifier, this.target);
      }
      throw error;
    }
  }

  async up(key: string, options?: { readonly local?: boolean }): Promise<void> {
    const description = this.describe(key);
    const modifier = isModifier(description.key) ? description.key : undefined;
    if (options?.local === true) {
      this.localKeys.delete(description.code);
      if (modifier !== undefined) this.localModifiers.delete(modifier);
    } else {
      this.release(description.code, modifier !== undefined && platformKey(key) === modifier);
    }
    await this.target.session.send('Input.dispatchKeyEvent', keyUpParams(description, this.modifiers()));
  }

  private release(code: string, byModifierName: boolean): void {
    const modifier = modifierOf(code);
    if (modifier === undefined) {
      this.shared.keys.delete(code);
      return;
    }
    for (const held of this.shared.keys.keys()) {
      if (held === code || (byModifierName && modifierOf(held) === modifier)) this.shared.keys.delete(held);
    }
    const owners = new Set<InputTarget>();
    for (const [held, holders] of this.shared.keys) if (modifierOf(held) === modifier) for (const owner of holders) owners.add(owner);
    if (owners.size > 0) this.shared.modifiers.set(modifier, owners);
    else this.shared.modifiers.delete(modifier);
  }

  forget(key: string): void {
    const code = KEY_LAYOUT.get(platformKey(key))?.code;
    if (code !== undefined) this.release(code, false);
  }

  async press(key: string): Promise<void> {
    await this.down(key, { local: true });
    const description = this.describe(key);
    this.localKeys.delete(description.code);
    if (isModifier(description.key)) this.localModifiers.delete(description.key);
    await this.up(key);
  }

  async type(character: string): Promise<void> {
    if (KEY_LAYOUT.has(character)) await this.press(character);
    else await this.insertText(character);
  }

  async insertText(text: string): Promise<void> {
    await this.target.session.send('Input.insertText', { text });
  }

  private describe(name: string): KeyDescription {
    return describeKey(name, this.modifiers(), false);
  }
}

export class Mouse {
  private x = 0;
  private y = 0;
  private localLastButton: MouseButton | 'none' = 'none';
  private readonly localButtons = new Set<MouseButton>();
  private readonly drag: HtmlDrag;

  constructor(
    private readonly target: InputTarget,
    private readonly keyboard: Keyboard,
    private readonly shared: HeldInput,
    dragProbe?: DragProbe,
  ) {
    this.drag = new HtmlDrag(target.session, dragProbe);
    keyboard.cancelsDrag(() => this.cancelDrag());
  }

  cancelDrag(): Promise<boolean> {
    return this.drag.end({ x: this.x, y: this.y, modifiers: modifiersMask(this.keyboard.modifiers()) }, true);
  }

  reset(): void {
    this.drag.reset();
    if (this.shared.dragOwner === this) this.shared.dragOwner = undefined;
    this.localButtons.clear();
    this.localLastButton = 'none';
    for (const button of this.shared.buttons.keys()) removeOwner(this.shared.buttons, button, this.target);
    if (this.shared.lastButton !== 'none' && !this.shared.buttons.has(this.shared.lastButton)) this.shared.setLastButton('none');
  }

  private heldButtons(): ReadonlySet<MouseButton> {
    return new Set([...this.shared.buttons.keys(), ...this.localButtons]);
  }

  private holdsLeft(): boolean {
    return this.heldButtons().has('left');
  }

  async move(x: number, y: number, budget?: InputBudget): Promise<void> {
    const point: DragPoint = { x, y, modifiers: modifiersMask(this.keyboard.modifiers()) };
    if (this.drag.active()) {
      this.x = x;
      this.y = y;
      await this.drag.over(point);
      return;
    }
    const button = this.localLastButton !== 'none' ? this.localLastButton : this.shared.lastButton;
    const buttons = buttonsMask(this.heldButtons());
    const send = async (): Promise<DragPoint> => {
      this.x = x;
      this.y = y;
      await this.target.session.send('Input.dispatchMouseEvent', { type: 'mouseMoved', button, buttons, force: pressure(buttons), ...point });
      return point;
    };
    if (!this.holdsLeft()) {
      await send();
      return;
    }
    try {
      await this.drag.move(send, {
        held: () => this.holdsLeft(),
        ...(budget === undefined ? {} : { signal: budget.call.signal, check: () => budget.check() }),
      });
    } finally {
      if (this.drag.active()) {
        if (this.holdsLeft()) this.shared.dragOwner = this;
        else void this.cancelDrag().catch(() => undefined);
      }
    }
  }

  async down(button: MouseButton = 'left', clickCount = 1, options?: { readonly local?: boolean }): Promise<void> {
    const local = options?.local === true;
    const hadLocal = this.localButtons.has(button);
    const previousLocalLast = this.localLastButton;
    const hadShared = this.shared.buttons.get(button)?.has(this.target) === true;
    const previousSharedLast = this.shared.lastButton;
    let write = 0;
    if (local) {
      this.localButtons.add(button);
      this.localLastButton = button;
    } else {
      addOwner(this.shared.buttons, button, this.target);
      write = this.shared.setLastButton(button);
    }
    const buttons = buttonsMask(this.heldButtons());
    try {
      await this.target.session.send('Input.dispatchMouseEvent', {
        type: 'mousePressed',
        button,
        buttons,
        force: pressure(buttons),
        x: this.x,
        y: this.y,
        modifiers: modifiersMask(this.keyboard.modifiers()),
        clickCount,
      });
    } catch (error) {
      if (local) {
        if (!hadLocal) this.localButtons.delete(button);
        this.localLastButton = previousLocalLast;
      } else {
        if (!hadShared) removeOwner(this.shared.buttons, button, this.target);
        if (this.shared.isLastWrite(write)) {
          this.shared.setLastButton(previousSharedLast !== 'none' && this.shared.buttons.has(previousSharedLast) ? previousSharedLast : 'none');
        }
      }
      throw error;
    }
  }

  async up(button: MouseButton = 'left', clickCount = 1, options?: { readonly local?: boolean; readonly cancel?: boolean }): Promise<void> {
    if (options?.local === true) {
      this.localButtons.delete(button);
      this.localLastButton = 'none';
    }
    this.shared.buttons.delete(button);
    this.shared.setLastButton('none');
    const modifiers = modifiersMask(this.keyboard.modifiers());
    if (button === 'left') {
      const owner = this.shared.dragOwner;
      this.shared.dragOwner = undefined;
      if (owner !== undefined && owner !== this) void owner.cancelDrag().catch(() => undefined);
      if (this.drag.active()) {
        await this.drag.end({ x: this.x, y: this.y, modifiers }, options?.cancel === true);
        return;
      }
    }
    const buttons = buttonsMask(this.heldButtons());
    await this.target.session.send('Input.dispatchMouseEvent', {
      type: 'mouseReleased',
      button,
      buttons,
      force: pressure(buttons),
      x: this.x,
      y: this.y,
      modifiers,
      clickCount,
    });
  }

  async click(x: number, y: number, button: MouseButton = 'left', clickCount = 1, budget?: InputBudget): Promise<void> {
    const moved = this.move(x, y, budget);
    if (this.holdsLeft()) {
      await moved.catch(() => undefined);
      budget?.check();
    }
    const events: Promise<void>[] = [moved];
    for (let count = 1; count <= clickCount; count += 1) events.push(this.down(button, count), this.up(button, count));
    await Promise.all(events);
  }

  async wheel(deltaX: number, deltaY: number): Promise<void> {
    const buttons = buttonsMask(this.heldButtons());
    await this.target.session.send('Input.dispatchMouseEvent', {
      type: 'mouseWheel',
      x: this.x,
      y: this.y,
      buttons,
      force: pressure(buttons),
      modifiers: modifiersMask(this.keyboard.modifiers()),
      deltaX,
      deltaY,
    });
  }
}

const LIFT_MS = 1;

export class Touchscreen {
  private touches = 0;
  private lastAt: number | undefined;

  constructor(
    private readonly target: InputTarget,
    private readonly keyboard: Keyboard,
  ) {}

  get started(): number {
    return this.touches;
  }

  start(x: number, y: number, at?: number): Promise<void> {
    this.touches += 1;
    this.lastAt = at;
    return this.send('touchStart', [{ x, y }], at);
  }

  async move(x: number, y: number, at?: number): Promise<void> {
    this.lastAt = at;
    await this.send('touchMove', [{ x, y }], at);
  }

  async end(): Promise<void> {
    await this.send('touchEnd', [], this.lastAt === undefined ? undefined : this.lastAt + LIFT_MS);
  }

  async cancel(): Promise<void> {
    await this.send('touchCancel', []);
  }

  private async send(type: 'touchStart' | 'touchMove' | 'touchEnd' | 'touchCancel', touchPoints: { readonly x: number; readonly y: number }[], at?: number): Promise<void> {
    await this.target.session.send('Input.dispatchTouchEvent', {
      type,
      touchPoints,
      modifiers: modifiersMask(this.keyboard.modifiers()),
      ...(at === undefined ? {} : { timestamp: at / 1_000 }),
    });
  }
}
