/**
 * The change wait and replay settle mode an agent action uses before the next
 * look. During cached replay, a `press` or `pressKey` that only moves the caret
 * in the uniquely focused text field arms no change wait and settles the next
 * replay look with `after-change` instead of `held-still`: its effect shows on
 * the first capture, and a key with nowhere to go (`Shift+End` at the end of
 * the text) would otherwise cost the whole window, while replay's relocation
 * and end-state polling still wait for any delayed control. Live agent steps
 * and every other replayed action still wait for the screen to leave the shape
 * they acted on, so a delayed render (such as a debounced selection toolbar or
 * an async file-input remount) is read before the next look returns.
 */

import { describe, expect, it } from 'vitest';
import { defineEngine, LOCATOR_ACTION_KINDS, type LocatorAction, type SemanticNode } from '@e2e-dev/core/lib/engine/index';
import type { ExecutorObservation, StepExecutorContext } from '@e2e-dev/core/lib/agent/executor';
import type { AgentCacheContext, ClaimedKey } from '@e2e-dev/core/lib/cache/context';
import { instructionDigest, paramsDigest } from '@e2e-dev/core/lib/cache/identity';
import { buildTraceEntry, type ActionTrace, type RecordedAction } from '@e2e-dev/core/lib/cache/trace';
import { attemptFixtures } from '../helpers/attempt-fixtures.ts';
import { startWith } from '../helpers/fake-engine.ts';
import { snapshot } from '../helpers/snapshot.ts';

/** How long after an action the fake app renders its effect: well inside the change wait, well past a held-still look. */
const RENDER_DELAY_MS = 400;
/** Page URL reported by the fake app and recorded on the trace. */
const EDITOR_URL = 'https://fixture.test/editor';

interface Field {
  readonly role?: string;
  readonly focused?: boolean;
  readonly expanded?: boolean;
  readonly readonly?: boolean;
  readonly extraNodes?: readonly SemanticNode[];
}

type FakeAction = LocatorAction | { readonly kind: 'pressKey'; readonly key: string };

interface FakeApp {
  readonly engine: ReturnType<typeof defineEngine>;
  /** Milliseconds between the last pre-Save action returning and the Save tap starting. */
  readonly betweenMs: () => number;
  /** How many `observe` calls ran between the last pre-Save action returning and the Save tap starting. */
  readonly observesBetween: () => number;
  /** Whether the delayed "Saved" status had already been observed when the Save tap started. */
  readonly sawSavedBeforeFollowUp: () => boolean;
}

/**
 * An app with one text field and a Save button. `reacts` decides whether a
 * pre-Save action renders a "Saved" status `RENDER_DELAY_MS` after it returns;
 * a tap on Save renders a "Done" status so a cached replay can verify its end
 * anchor.
 */
function app(field: Field, reacts: (action: FakeAction) => boolean): FakeApp {
  let renderedAt: number | undefined;
  let savedObserved = false;
  let done = false;
  let lastActionEndedAt: number | undefined;
  let observesSinceLastAction = 0;
  let followUpDelayMs = 0;
  let followUpObserves = 0;
  let savedBeforeFollowUp = false;
  const editor: SemanticNode = {
    ref: { id: 'editor', revision: '' },
    role: field.role ?? 'textbox',
    text: 'release approved',
    states: {
      ...(field.focused === true ? { focused: true } : {}),
      ...(field.expanded === undefined ? {} : { expanded: field.expanded }),
      ...(field.readonly === true ? { readonly: true } : {}),
    },
  };
  const save: SemanticNode = { ref: { id: 'save', revision: '' }, role: 'button', name: 'Save' };
  const status: SemanticNode = { ref: { id: 'status', revision: '' }, role: 'status', text: 'Saved' };
  const finished: SemanticNode = { ref: { id: 'done', revision: '' }, role: 'status', text: 'Done' };
  const notePreSaveAction = (action: FakeAction): void => {
    if (reacts(action)) renderedAt = Date.now() + RENDER_DELAY_MS;
    lastActionEndedAt = Date.now();
    observesSinceLastAction = 0;
  };
  const engine = defineEngine({
    name: 'fake',
    version: '1',
    platform: 'custom',
    start: startWith({
      observe: async () => {
        if (lastActionEndedAt !== undefined && !done) observesSinceLastAction += 1;
        const nodes: SemanticNode[] = [editor, ...(field.extraNodes ?? []), save];
        if (renderedAt !== undefined && Date.now() >= renderedAt) {
          savedObserved = true;
          nodes.push(status);
        }
        if (done) nodes.push(finished);
        return snapshot(nodes, { location: EDITOR_URL });
      },
      actions: { kinds: LOCATOR_ACTION_KINDS },
      perform: async (ref, action) => {
        if (lastActionEndedAt !== undefined && ref.id === 'save' && action.kind === 'tap') {
          followUpDelayMs = Date.now() - lastActionEndedAt;
          followUpObserves = observesSinceLastAction;
          savedBeforeFollowUp = savedObserved;
          done = true;
          return;
        }
        notePreSaveAction(action);
      },
      keyboard: {
        type: async () => undefined,
        press: async ({ key }) => {
          notePreSaveAction({ kind: 'pressKey', key });
        },
      },
    }),
  });
  return {
    engine,
    betweenMs: () => followUpDelayMs,
    observesBetween: () => followUpObserves,
    sawSavedBeforeFollowUp: () => savedBeforeFollowUp,
  };
}

/** A read-only cache context that always serves `trace` as a hit for one step. */
function cachedTrace(trace: ActionTrace): AgentCacheContext {
  const keyHash = 'a'.repeat(64);
  const entry = buildTraceEntry(trace);
  const claim: ClaimedKey = {
    keyHash,
    context: {
      cacheSchema: 'trace-1',
      policyVersion: 'conservative/6',
      project: 'p'.repeat(64),
      platform: 'custom',
      engineName: 'fake',
      appIdentity: 'i'.repeat(64),
      agentContextDigest: 'c'.repeat(64),
    },
    step: {
      testId: 'test',
      targetId: 'fake',
      instructionDigest: instructionDigest('edit the document'),
      paramsDigest: paramsDigest(undefined),
      callIndex: 0,
      agent: 'default',
    },
  };
  return {
    mode: 'read-only',
    store: {
      writable: false,
      read: async () => ({ status: 'hit', entry, bytes: 1 }),
      write: async () => undefined,
    },
    replayEligible: true,
    strict: { advice: 're-record', recordAdvice: 'record' },
    claimKey: () => claim,
    staged: [],
  };
}

/** Replays `first` (one action or a sequence) followed by a tap on Save through the trace cache. */
async function replayAfter(
  fake: FakeApp,
  first: RecordedAction | readonly RecordedAction[],
): Promise<{ readonly betweenMs: number; readonly observesBetween: number; readonly sawSaved: boolean }> {
  const leading = Array.isArray(first) ? first : [first];
  const trace: ActionTrace = {
    startPath: EDITOR_URL,
    actions: [
      ...leading,
      { name: 'tap', summary: 'tap button "Save"', target: { role: 'button', name: 'Save' } },
    ],
    endAnchors: [{ role: 'status', text: 'Done' }],
    summary: 'done',
    executor: { name: 'test' },
  };
  const { fixtures } = await attemptFixtures(fake.engine, {
    cache: cachedTrace(trace),
    config: {
      agents: {
        default: {
          executor: {
            name: 'test',
            async runStep() {
              throw new Error('expected cached replay to finish without invoking the live executor');
            },
          },
        },
      },
    },
  });
  await fixtures.agent.act('edit the document');
  return {
    betweenMs: fake.betweenMs(),
    observesBetween: fake.observesBetween(),
    sawSaved: fake.sawSavedBeforeFollowUp(),
  };
}

/** Runs one live step that observes, acts once, and observes again; returns the second look. */
async function liveLookAfter(
  fake: FakeApp,
  act: (actions: StepExecutorContext['actions']) => Promise<void>,
): Promise<ExecutorObservation> {
  let after: ExecutorObservation | undefined;
  const { fixtures } = await attemptFixtures(fake.engine, {
    config: {
      agents: {
        default: {
          executor: {
            name: 'test',
            async runStep(context) {
              await context.observe();
              await act(context.actions);
              after = await context.observe();
              return { status: 'passed', summary: 'done' };
            },
          },
        },
      },
    },
  });
  await fixtures.agent.act('edit the document');
  if (after === undefined) throw new Error('the step never looked after its action');
  return after;
}

/** Recorded descriptor for the fake editor field. */
function editorTarget(field: Field) {
  return { role: field.role ?? 'textbox', text: 'release approved' };
}

describe('the change wait after an agent action', () => {
  it.each(['Shift+End', 'ArrowLeft', 'Control+Shift+ArrowLeft', 'Home', 'Control+a', 'Meta+a'])(
    'arms none and takes one after-change capture during replay after %s on the focused text field, which changed nothing',
    async (key) => {
      const { betweenMs, observesBetween } = await replayAfter(
        app({ focused: true }, () => false),
        { name: 'press', summary: `press "${key}"`, target: editorTarget({ focused: true }), key },
      );
      expect(betweenMs).toBeLessThan(1_000);
      expect(observesBetween).toBe(1);
    },
  );

  it('arms none and takes one after-change capture during replay after a caret key on a focused search field, which changed nothing', async () => {
    const field: Field = { role: 'searchbox', focused: true };
    const { betweenMs, observesBetween } = await replayAfter(
      app(field, () => false),
      { name: 'press', summary: 'press "End"', target: editorTarget(field), key: 'End' },
    );
    expect(betweenMs).toBeLessThan(1_000);
    expect(observesBetween).toBe(1);
  });

  it.each(['Shift+ArrowRight', 'Shift+End', 'ArrowLeft', 'Home', 'Control+a', 'Meta+a'])(
    'arms none and takes one after-change capture during replay after free pressKey(%s) on a uniquely focused text field',
    async (key) => {
      const { betweenMs, observesBetween } = await replayAfter(
        app({ focused: true }, () => false),
        { name: 'pressKey', summary: `press "${key}"`, key },
      );
      expect(betweenMs).toBeLessThan(1_000);
      expect(observesBetween).toBe(1);
    },
  );

  it('arms none and takes one after-change capture during replay across a press -> pressKey caret chain', async () => {
    const { betweenMs, observesBetween } = await replayAfter(
      app({ focused: true }, () => false),
      [
        { name: 'press', summary: 'press "Shift+ArrowRight"', target: editorTarget({ focused: true }), key: 'Shift+ArrowRight' },
        { name: 'pressKey', summary: 'press "Shift+ArrowRight"', key: 'Shift+ArrowRight' },
        { name: 'pressKey', summary: 'press "Shift+ArrowRight"', key: 'Shift+ArrowRight' },
      ],
    );
    expect(betweenMs).toBeLessThan(1_000);
    expect(observesBetween).toBe(1);
  });

  it('arms none and takes one after-change capture during replay after free pressKey on a uniquely focused search field', async () => {
    const { betweenMs, observesBetween } = await replayAfter(
      app({ role: 'searchbox', focused: true }, () => false),
      { name: 'pressKey', summary: 'press "End"', key: 'End' },
    );
    expect(betweenMs).toBeLessThan(1_000);
    expect(observesBetween).toBe(1);
  });

  it.each([
    ['no focused node', {}, 'ArrowRight'],
    [
      'multiple focused nodes',
      {
        focused: true,
        extraNodes: [{ ref: { id: 'other', revision: '' }, role: 'textbox', text: 'other', states: { focused: true } }],
      },
      'ArrowRight',
    ],
    ['a focused combobox', { role: 'combobox', focused: true }, 'ArrowRight'],
    ['a focused field with an expand state', { focused: true, expanded: false }, 'ArrowRight'],
    ['a focused read-only field', { focused: true, readonly: true }, 'ArrowRight'],
    ['Tab on a focused text field', { focused: true }, 'Tab'],
    ['Enter on a focused text field', { focused: true }, 'Enter'],
    ['ArrowDown on a focused text field', { focused: true }, 'ArrowDown'],
    ['Alt+ArrowLeft on a focused text field', { focused: true }, 'Alt+ArrowLeft'],
    ['Control+Shift+a on a focused text field', { focused: true }, 'Control+Shift+a'],
  ] satisfies readonly (readonly [string, Field, string])[])(
    'still waits during replay for a delayed render after free pressKey with %s',
    async (_name, field, key) => {
      const { sawSaved, observesBetween } = await replayAfter(
        app(field, (action) => action.kind === 'pressKey'),
        { name: 'pressKey', summary: `press "${key}"`, key },
      );
      expect(sawSaved).toBe(true);
      expect(observesBetween).toBeGreaterThanOrEqual(2);
    },
  );

  it('still waits during replay after free pressKey when a non-caret action ran since the last observation', async () => {
    const afterTab = await replayAfter(
      app({ focused: true }, (action) => action.kind === 'pressKey' && action.key === 'ArrowRight'),
      [
        { name: 'pressKey', summary: 'press "Tab"', key: 'Tab' },
        { name: 'pressKey', summary: 'press "ArrowRight"', key: 'ArrowRight' },
      ],
    );
    expect(afterTab.sawSaved).toBe(true);
    expect(afterTab.observesBetween).toBeGreaterThanOrEqual(2);

    const afterTap = await replayAfter(
      app({ focused: true }, (action) => action.kind === 'pressKey' && action.key === 'ArrowRight'),
      [
        { name: 'tap', summary: 'tap editor', target: editorTarget({ focused: true }) },
        { name: 'pressKey', summary: 'press "ArrowRight"', key: 'ArrowRight' },
      ],
    );
    expect(afterTap.sawSaved).toBe(true);
    expect(afterTap.observesBetween).toBeGreaterThanOrEqual(2);
  });

  it('still waits during replay for a delayed render after a tap on a button', async () => {
    const { sawSaved } = await replayAfter(
      app({ focused: true }, (action) => action.kind === 'tap'),
      { name: 'tap', summary: 'tap button "Save"', target: { role: 'button', name: 'Save' } },
    );
    expect(sawSaved).toBe(true);
  });

  it.each([
    ['a submit key on the focused field', { focused: true }, 'Enter'],
    ['a key that moves through suggestions', { focused: true }, 'ArrowDown'],
    ['a key with Alt held, a browser\'s back', { focused: true }, 'Alt+ArrowLeft'],
    ['select all with Shift held', { focused: true }, 'Control+Shift+a'],
    ['a caret key on a field without focus', {}, 'ArrowLeft'],
    ['a caret key on a combobox', { role: 'combobox', focused: true }, 'ArrowLeft'],
    ['a caret key on a field that reports an expand state', { focused: true, expanded: false }, 'ArrowLeft'],
    ['a caret key on a read-only field', { focused: true, readonly: true }, 'ArrowLeft'],
  ] satisfies readonly (readonly [string, Field, string])[])('still waits during replay for a delayed render after %s', async (_name, field, key) => {
    const { sawSaved } = await replayAfter(
      app(field, (action) => action.kind === 'press'),
      { name: 'press', summary: `press "${key}"`, target: editorTarget(field), key },
    );
    expect(sawSaved).toBe(true);
  });

  it('still waits during replay for a delayed render after a tap on the focused field, where a device may open its edit menu', async () => {
    const { sawSaved } = await replayAfter(
      app({ focused: true }, (action) => action.kind === 'tap'),
      { name: 'tap', summary: 'tap editor', target: editorTarget({ focused: true }) },
    );
    expect(sawSaved).toBe(true);
  });

  it.each(['ArrowRight', 'Shift+ArrowRight', 'Shift+End'])(
    'still waits in a live agent step for a delayed render after %s on a focused text field',
    async (key) => {
      const after = await liveLookAfter(
        app({ focused: true }, (action) => action.kind === 'press'),
        (actions) => actions.press({ id: 'editor' }, key),
      );
      expect(after.text).toContain('Saved');
    },
  );

  it.each(['ArrowRight', 'Shift+ArrowRight', 'Shift+End'])(
    'still waits in a live agent step for a delayed render after pressKey(%s) on a focused text field',
    async (key) => {
      const after = await liveLookAfter(
        app({ focused: true }, (action) => action.kind === 'pressKey'),
        (actions) => actions.pressKey(key),
      );
      expect(after.text).toContain('Saved');
    },
  );

  it('still waits in a live agent step for a delayed render after a tap on a button', async () => {
    const after = await liveLookAfter(
      app({ focused: true }, (action) => action.kind === 'tap'),
      (actions) => actions.tap({ id: 'save' }),
    );
    expect(after.text).toContain('Saved');
  });

  it('still waits during replay for a 400 ms async file-input remount between tap and upload on the same target', async () => {
    let remountAt: number | undefined;
    let uploadedRef: string | undefined;
    let done = false;
    const oldInput: SemanticNode = { ref: { id: 'file-old', revision: '' }, role: 'button', name: 'Choose file', testId: 'file-input' };
    const newInput: SemanticNode = { ref: { id: 'file-new', revision: '' }, role: 'button', name: 'Choose file', testId: 'file-input' };
    const finished: SemanticNode = { ref: { id: 'done', revision: '' }, role: 'status', text: 'Uploaded' };
    const engine = defineEngine({
      name: 'fake',
      version: '1',
      platform: 'custom',
      start: startWith({
        observe: async () => {
          const input = remountAt !== undefined && Date.now() >= remountAt ? newInput : oldInput;
          const nodes: SemanticNode[] = [input];
          if (done) nodes.push(finished);
          return snapshot(nodes, { location: EDITOR_URL });
        },
        actions: { kinds: LOCATOR_ACTION_KINDS },
        perform: async (ref, action) => {
          if (action.kind === 'tap') {
            remountAt = Date.now() + RENDER_DELAY_MS;
            return;
          }
          if (action.kind === 'setInputFiles') {
            uploadedRef = ref.id;
            done = true;
          }
        },
      }),
    });
    const target = { role: 'button', name: 'Choose file', testId: 'file-input' };
    const trace: ActionTrace = {
      startPath: EDITOR_URL,
      actions: [
        { name: 'tap', summary: 'tap button "Choose file"', target },
        { name: 'upload', summary: 'upload to "Choose file"', target: { ...target }, paths: ['sample:notes.txt'] },
      ],
      endAnchors: [{ role: 'status', text: 'Uploaded' }],
      summary: 'uploaded',
      executor: { name: 'test' },
    };
    const { fixtures } = await attemptFixtures(engine, {
      cache: cachedTrace(trace),
      config: {
        agents: {
          default: {
            executor: {
              name: 'test',
              async runStep() {
                throw new Error('expected cached replay to finish without invoking the live executor');
              },
            },
          },
        },
      },
    });
    await fixtures.agent.act('edit the document');
    expect(uploadedRef).toBe('file-new');
  });
});
