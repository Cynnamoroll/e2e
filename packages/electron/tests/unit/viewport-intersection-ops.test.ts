/**
 * The page side of `viewportIntersection`, run as source text the way
 * `devtools.ts` sends it, against scripted boxes and computed styles.
 */

import { describe, expect, it } from 'vitest';
import { nodeOp } from '../../src/in-page/node-ops.ts';

interface Rect {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
  readonly width: number;
  readonly height: number;
}

function rect(left: number, top: number, width: number, height: number): Rect {
  return { left, top, right: left + width, bottom: top + height, width, height };
}

interface FakeStyle {
  position?: string;
  display?: string;
  overflowX?: string;
  overflowY?: string;
  transform?: string;
  translate?: string;
  scale?: string;
  rotate?: string;
  perspective?: string;
  filter?: string;
  backdropFilter?: string;
  contain?: string;
  containerType?: string;
  contentVisibility?: string;
  willChange?: string;
}

class FakeElement {
  readonly isConnected = true;
  parentElement: FakeElement | null = null;
  readonly clientLeft: number;
  readonly clientTop: number;
  readonly clientWidth: number;
  readonly clientHeight: number;
  readonly offsetWidth: number;
  readonly offsetHeight: number;

  constructor(
    private readonly box: Rect,
    readonly style: FakeStyle = {},
    layout: {
      readonly clientLeft?: number;
      readonly clientTop?: number;
      readonly clientWidth?: number;
      readonly clientHeight?: number;
      readonly offsetWidth?: number;
      readonly offsetHeight?: number;
    } = {},
  ) {
    this.clientLeft = layout.clientLeft ?? 0;
    this.clientTop = layout.clientTop ?? 0;
    this.clientWidth = layout.clientWidth ?? box.width;
    this.clientHeight = layout.clientHeight ?? box.height;
    this.offsetWidth = layout.offsetWidth ?? box.width;
    this.offsetHeight = layout.offsetHeight ?? box.height;
  }

  getBoundingClientRect(): Rect {
    return this.box;
  }

  getRootNode(): object {
    return {};
  }
}

const DEFAULT_STYLE: Required<FakeStyle> = {
  position: 'static',
  display: 'block',
  overflowX: 'visible',
  overflowY: 'visible',
  transform: 'none',
  translate: 'none',
  scale: 'none',
  rotate: 'none',
  perspective: 'none',
  filter: 'none',
  backdropFilter: 'none',
  contain: 'none',
  containerType: 'normal',
  contentVisibility: 'visible',
  willChange: 'auto',
};

/** Links a chain of elements from outermost ancestor to innermost target and runs `viewportIntersection`. */
function measure(chain: readonly FakeElement[], viewport = { width: 1280, height: 720 }): { readonly intersects: boolean; readonly ratio: number } {
  const html = new FakeElement(rect(0, 0, viewport.width, viewport.height));
  const body = new FakeElement(rect(0, 0, viewport.width, viewport.height));
  body.parentElement = html;
  let parent: FakeElement = body;
  for (const el of chain) {
    el.parentElement = parent;
    parent = el;
  }
  const run: (node: FakeElement, name: 'viewportIntersection', args: readonly []) => { readonly intersects: boolean; readonly ratio: number } = new Function(
    'Element',
    'HTMLElement',
    'document',
    'getComputedStyle',
    'innerWidth',
    'innerHeight',
    `return (${nodeOp.toString()})`,
  )(
    FakeElement,
    FakeElement,
    { documentElement: html, body },
    (el: FakeElement) => ({ ...DEFAULT_STYLE, ...el.style }),
    viewport.width,
    viewport.height,
  );
  return run(chain.at(-1)!, 'viewportIntersection', []);
}

describe('viewportIntersection', () => {
  it('leaves a position:fixed target unclipped by a plain overflow:hidden ancestor', () => {
    const scroller = new FakeElement(rect(0, 0, 200, 100), { overflowX: 'hidden', overflowY: 'hidden' });
    const target = new FakeElement(rect(0, 150, 100, 40), { position: 'fixed' });

    expect(measure([scroller, target])).toEqual({ intersects: true, ratio: 1 });
  });

  it('clips a position:fixed target inside a transform + overflow:auto scroller', () => {
    const scroller = new FakeElement(rect(0, 0, 200, 100), {
      transform: 'translateZ(0)',
      overflowX: 'auto',
      overflowY: 'auto',
    });
    const halfClipped = new FakeElement(rect(0, 80, 100, 40), { position: 'fixed' });
    const fullyClipped = new FakeElement(rect(0, 150, 100, 40), { position: 'fixed' });

    expect(measure([scroller, halfClipped])).toEqual({ intersects: true, ratio: 0.5 });
    expect(measure([scroller, fullyClipped])).toEqual({ intersects: false, ratio: 0 });
  });

  it('clips a position:fixed target inside a transform wrapper by an outer overflow:hidden scroller', () => {
    const outerScroller = new FakeElement(rect(0, 0, 200, 100), { overflowX: 'hidden', overflowY: 'hidden' });
    const transformWrapper = new FakeElement(rect(0, 0, 200, 300), {
      transform: 'translateZ(0)',
      overflowX: 'visible',
      overflowY: 'visible',
    });
    const target = new FakeElement(rect(0, 80, 100, 40), { position: 'fixed' });

    expect(measure([outerScroller, transformWrapper, target])).toEqual({ intersects: true, ratio: 0.5 });
  });

  it.each([
    ['filter + overflow:hidden', { filter: 'blur(0px)', overflowX: 'hidden', overflowY: 'hidden' }],
    ['contain:paint', { contain: 'paint', overflowX: 'visible', overflowY: 'visible' }],
    ['will-change:transform + overflow:hidden', { willChange: 'transform', overflowX: 'hidden', overflowY: 'hidden' }],
  ] as const)('clips a position:fixed target inside a %s ancestor', (_label, ancestorStyle) => {
    const ancestor = new FakeElement(rect(0, 0, 200, 100), ancestorStyle);
    const target = new FakeElement(rect(0, 80, 100, 40), { position: 'fixed' });

    expect(measure([ancestor, target])).toEqual({ intersects: true, ratio: 0.5 });
  });

  it('clips a position:absolute target inside a static transform + overflow:hidden ancestor', () => {
    const ancestor = new FakeElement(rect(0, 0, 200, 100), {
      position: 'static',
      transform: 'translateX(0px)',
      overflowX: 'hidden',
      overflowY: 'hidden',
    });
    const target = new FakeElement(rect(0, 80, 100, 40), { position: 'absolute' });

    expect(measure([ancestor, target])).toEqual({ intersects: true, ratio: 0.5 });
  });

  it('scales client padding-box edges for CSS-scaled clipping ancestors', () => {
    // 100x100 layout box with 2px border scaled 2x -> visual padding box is [4, 196] x [4, 196].
    const scaled = new FakeElement(
      rect(0, 0, 200, 200),
      { transform: 'scale(2)', overflowX: 'hidden', overflowY: 'hidden' },
      { offsetWidth: 100, offsetHeight: 100, clientLeft: 2, clientTop: 2, clientWidth: 96, clientHeight: 96 },
    );
    const target = new FakeElement(rect(0, 0, 100, 100), { position: 'fixed' });

    // Clipped to [4, 100] x [4, 100] -> 96 * 96 / 10000 = 0.9216.
    const result = measure([scaled, target]);
    expect(result.intersects).toBe(true);
    expect(result.ratio).toBeCloseTo(0.9216, 4);
  });
});
