import { EngineError, type ScrollDirection, type ScrollEdge } from '@e2e-dev/core/engine';
import { scrollBoxAt, type ProjectedNode } from './nodes.ts';
import { centreOf } from './support.ts';
import type { Rect } from './wire.ts';

const RESTLESS_ROLES: ReadonlySet<string> = new Set(['progressbar', 'status']);

const MAX_EDGE_DRAGS = 3;

const MOST_BOUNCE = 0.55;
const BOUNCE_CAP_MS = 1_500;
const BOUNCE_POLL_MS = 100;

const REST_CAP_MS = 2_000;

const MOST_DRIFT = 1;

const OWN_CHANGES_AT_EDGE = 2;
const OWN_CHANGES_UNSEEN_EDGE = 3;

export const EDGE_DIRECTION: Readonly<Record<ScrollEdge, ScrollDirection>> = { top: 'up', bottom: 'down', left: 'left', right: 'right' };

interface EdgeDevice {
  readonly holdMs: number;
  readonly dragLength: number;
  readonly along: Axis;
  readonly springs: boolean;
  drag(count: number): Promise<void>;
  read(): Promise<string | undefined>;
  showsEdge(): boolean | undefined;
  remainingMs(): number;
  wait(ms: number): Promise<void>;
  readonly frames?: { cameToRest(limitMs: number): Promise<boolean> };
}

type Axis = 'x' | 'y';

export async function dragToEdge(device: EdgeDevice, before: string | undefined): Promise<void> {
  let last = before;
  let drags = 0;
  let readMs = 0;
  let dragMs = device.holdMs;
  let doubted = false;
  for (let passes = 0; ; passes += 1) {
    const count = doubted ? 1 : Math.min(passes + 1, MAX_EDGE_DRAGS);
    if (passes > 0 && device.remainingMs() < readMs + dragMs * count) {
      const reason = last === undefined
        ? `the screen was read with nodes left out (the tree was cut) after ${drags} drags, so the edge could not be confirmed`
        : `the content was still moving after ${drags} drags when the budget ran out`;
      throw new EngineError('OPERATION_TIMEOUT', reason, { retryable: false });
    }
    const dragStarted = Date.now();
    await device.drag(count);
    drags += count;
    const readStarted = Date.now();
    dragMs = Math.max(device.holdMs, (readStarted - dragStarted) / count);
    let after = await device.read();
    let still = true;
    readMs = Date.now() - readStarted;
    const { frames } = device;
    const atEdge = frames === undefined ? undefined : device.showsEdge();
    const moreAhead = !device.springs && atEdge === false;
    if (after === last ? !moreAhead || doubted : atEdge === true || (!moreAhead && bounces(last, after, device.dragLength * MOST_BOUNCE))) {
      const waitMs = Math.min(REST_CAP_MS, device.remainingMs() - readMs);
      if (frames !== undefined && waitMs > 0 && (await frames.cameToRest(waitMs))) after = await device.read();
      else if (frames !== undefined || after !== last) ({ last: after, still } = await readStill(device, after, readMs));
    }
    if (still && after !== last && device.showsEdge() !== false) {
      const place = await changedInPlace(device, last, after, Math.min(REST_CAP_MS, Date.now() - dragStarted), readMs);
      if (place?.at === 'rest') {
        after = place.shown;
        last = place.shown;
      } else if (place?.at === 'move') {
        ({ last: after, still } = await readStill(device, place.shown, readMs));
      } else if (place !== undefined) {
        after = place.shown;
      }
    }
    if (still && after !== undefined && after === last) {
      if (doubted || frames === undefined || device.showsEdge() !== false) return;
      doubted = true;
    } else {
      doubted = false;
    }
    last = after;
  }
}

async function readStill(device: EdgeDevice, first: string | undefined, readMs: number): Promise<{ readonly last: string | undefined; readonly still: boolean }> {
  const until = Date.now() + BOUNCE_CAP_MS;
  let last = first;
  while (Date.now() < until && device.remainingMs() > BOUNCE_POLL_MS + readMs) {
    await device.wait(BOUNCE_POLL_MS);
    const next = await device.read();
    if (next === last || alike(partsOf(last), partsOf(next), device.along)) return { last: next, still: true };
    last = next;
  }
  return { last, still: false };
}

async function changedInPlace(
  device: EdgeDevice,
  before: string | undefined,
  shown: string | undefined,
  limitMs: number,
  readMs: number,
): Promise<{ readonly at: 'rest' | 'move' | 'changed'; readonly shown: string } | undefined> {
  const was = partsOf(before);
  let now = partsOf(shown);
  if (was === undefined || now === undefined || !alike(was, now, device.along)) return undefined;
  const started = Date.now();
  const ownChanges = device.showsEdge() === true ? OWN_CHANGES_AT_EDGE : OWN_CHANGES_UNSEEN_EDGE;
  const changes = now.map((fields) => fields.map((): FieldChanges => ({ count: 0, at: started, paceMs: 0 })));
  const watchUntil = (): number => {
    let until = started + limitMs;
    for (const { count, at, paceMs } of changes.flat()) {
      if (count === 1) until = Math.max(until, started + limitMs * 2);
      else if (count > 1 && count < ownChanges) until = Math.max(until, at + paceMs * 2 + BOUNCE_POLL_MS);
    }
    return until;
  };
  let latest: string | undefined;
  while (Date.now() < watchUntil() && device.remainingMs() > BOUNCE_POLL_MS + readMs) {
    await device.wait(BOUNCE_POLL_MS);
    const next = await device.read();
    const parts = partsOf(next);
    if (next === undefined || parts === undefined) return undefined;
    if (!alike(now, parts, device.along)) return { at: 'move', shown: next };
    const readAt = Date.now();
    for (const [at, fields] of changes.entries()) {
      for (const [part, change] of fields.entries()) {
        if (now[at]?.[part] === parts[at]?.[part]) continue;
        change.paceMs = readAt - change.at;
        change.count += 1;
        change.at = readAt;
      }
    }
    now = parts;
    latest = next;
    if (was.every((fields, at) => fields.every((field, part) => field === parts[at]?.[part] || (changes[at]?.[part]?.count ?? 0) >= ownChanges))) return { at: 'rest', shown: next };
  }
  return latest === undefined ? undefined : { at: 'changed', shown: latest };
}

interface FieldChanges {
  count: number;
  at: number;
  paceMs: number;
}

function partsOf(signature: string | undefined): string[][] | undefined {
  const lines = signature?.split('\n').map((line) => line.split('\u0000'));
  return lines?.every((fields) => fields.length === 6) === true ? lines : undefined;
}

function alike(before: readonly string[][] | undefined, after: readonly string[][] | undefined, along: Axis): boolean {
  if (before === undefined || after?.length !== before.length) return false;
  return before.every(([role, , , , testId, box = ''], at) => {
    const [nowRole, , , , nowTestId, nowBox = ''] = after[at] ?? [];
    return role === nowRole && testId === nowTestId && Math.abs(middleOf(box, along) - middleOf(nowBox, along)) <= MOST_DRIFT;
  });
}

function middleOf(box: string, along: Axis): number {
  const [x = 0, y = 0, width = 0, height = 0] = box.split(',').map(Number);
  return along === 'y' ? y + height / 2 : x + width / 2;
}

function bounces(before: string | undefined, after: string | undefined, furthest: number): boolean {
  if (before === undefined || after === undefined || before === after) return false;
  const places = placesOf(before);
  const moves: number[] = [];
  for (const [who, [x, y]] of placesOf(after)) {
    const from = places.get(who);
    const moved = from === undefined ? 0 : Math.max(Math.abs(x - from[0]), Math.abs(y - from[1]));
    if (moved > 0) moves.push(moved);
  }
  return moves.filter((moved) => moved <= furthest).length * 2 > moves.length;
}

function placesOf(signature: string): Map<string, readonly [x: number, y: number]> {
  return new Map(signature.split('\n').map(whoAndPlace));
}

function whoAndPlace(line: string): [who: string, place: readonly [x: number, y: number]] {
  const fields = line.split('\u0000');
  const [role = '', , , , testId = ''] = fields;
  const [x = 0, y = 0] = (fields.at(-1) ?? '').split(',').map(Number);
  return [testId === '' ? fields.slice(0, -1).join('\u0000') : `${role}\u0000${testId}`, [x, y]];
}

export function regionSignature(index: readonly ProjectedNode[], region: Rect): string {
  const lines: string[] = [];
  for (const { node } of index) {
    const rect = node.rect;
    if (rect === undefined || (node.role !== undefined && RESTLESS_ROLES.has(node.role))) continue;
    if (rect.x >= region.x + region.width || rect.x + rect.width <= region.x) continue;
    if (rect.y >= region.y + region.height || rect.y + rect.height <= region.y) continue;
    const box = [rect.x, rect.y, rect.width, rect.height].map(Math.round).join(',');
    const fields = [node.role, node.name, node.text, node.value, node.testId].map(inOneField);
    lines.push([...fields, box].join('\u0000'));
  }
  return lines.join('\n');
}

function inOneField(text: string | undefined): string {
  return (text ?? '').replaceAll('\n', ' ').replaceAll('\u0000', ' ');
}

export function showsEdge(index: readonly ProjectedNode[], region: Rect, edge: ScrollEdge): boolean | undefined {
  if (edge === 'left' || edge === 'right') return undefined;
  const box = scrollBoxAt(index, centreOf(region), EDGE_DIRECTION[edge]);
  if (box === undefined) return undefined;
  return edge === 'top' ? !box.hiddenAbove : !box.hiddenBelow;
}

export function clipTo(rect: Rect, size: { readonly width: number; readonly height: number }): Rect {
  const x = Math.max(0, rect.x);
  const y = Math.max(0, rect.y);
  return {
    x,
    y,
    width: Math.max(0, Math.min(size.width, rect.x + rect.width) - x),
    height: Math.max(0, Math.min(size.height, rect.y + rect.height) - y),
  };
}

export function above(region: Rect, top: number | undefined): Rect {
  if (top === undefined || top >= region.y + region.height) return region;
  return { ...region, height: Math.max(0, top - region.y) };
}
