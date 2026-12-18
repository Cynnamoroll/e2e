/** Scrolling to text settles each page once, including on a zero-turn replay. */

import { describe, expect, it } from 'vitest';
import type { StepExecutor } from '@e2e-dev/core/lib/agent/executor';
import type { EngineErrorCode, ViewportIntersection } from '@e2e-dev/core/lib/engine/index';
import { isE2EError } from '@e2e-dev/core/lib/internal/errors';
import { engineFailure } from '../helpers/engine-runtime.ts';
import { createFakeEngine, FAKE_APP, FAKE_APP_URL } from '../helpers/fake-engine.ts';
import { nodeIdFor } from '../helpers/fake-loop-model.ts';
import { createProject, resultByTitle, runExisting } from '../helpers/run-project.ts';
import type { ScriptedNode } from '../helpers/scripted-scene.ts';

const SUITE = `import { test, expect } from 'e2e';
test('reaches and taps the row', async ({ app, agent, screen }) => {
  await app.open();
  await agent.act('reach and tap the final row');
  await expect(screen.getByRole('status', { name: 'Result' })).toHaveText('tapped');
});`;

describe('the look after scrolling to text', () => {
  it.each([0, 2])('keeps the stability check without another change wait after %i pages', async (pages) => {
    let observations = 0;
    let afterScroll = 0;
    let executorCalls = 0;
    let observationsAtLastSwipe = 0;
    const beforeTap: number[] = [];
    const fake = createFakeEngine({
      platform: 'ios',
      actions: ['tap', 'swipe'],
      observe: () => { observations += 1; },
      perform: (_ref, action) => {
        if (action.kind === 'swipe') observationsAtLastSwipe = observations;
        if (action.kind === 'tap') beforeTap.push(observations - observationsAtLastSwipe);
      },
      scene: () => {
        const result: ScriptedNode = { id: 'result', role: 'status', name: 'Result', text: 'waiting' };
        return [result, {
          id: 'row', role: 'button', name: 'Final row', appearsAfterSwipes: pages,
          rect: { x: 0, y: 20, width: 100, height: 40 },
          on: (action) => { if (action.kind === 'tap') result.text = 'tapped'; },
        }];
      },
    });
    const executor: StepExecutor = {
      name: 'scroll-settle', version: '1',
      async runStep(context) {
        executorCalls += 1;
        await context.observe();
        await context.actions.scrollUntil('Final row', 'down');
        const started = observations;
        const screen = await context.observe();
        afterScroll = observations - started;
        await context.actions.tap({ id: nodeIdFor(screen.text, /button "Final row"/u) });
        return { status: 'passed', summary: 'tapped the final row' };
      },
    };
    const project = createProject({ 'tests/scroll.e2e.ts': SUITE });
    const options = {
      appUrl: FAKE_APP_URL,
      config: { tests: 'tests/**/*.e2e.ts', targets: [{ name: 'device', engine: fake.engine, app: FAKE_APP }], agents: { default: { executor } }, cache: 'read-write' as const },
    };
    try {
      const recorded = await runExisting(project, options);
      const replayed = await runExisting(project, options);
      expect(recorded.exitCode, JSON.stringify(recorded.report.run.errors)).toBe(0);
      expect(replayed.exitCode).toBe(0);
      expect(executorCalls).toBe(1);
      const replay = resultByTitle(replayed, 'reaches and taps the row').attempts[0]!.steps.find((step) => step.api === 'agent.act');
      expect(replay?.cache).toMatchObject({ mode: 'self-finalized', replayedActions: 2 });
      expect(afterScroll).toBe(2);
      if (pages > 0) expect(beforeTap).toEqual([4, 4]);
    } finally {
      project.cleanup();
    }
  });

  it('still waits for the final scrollIntoView operation to change the screen', async () => {
    let afterScroll: string | undefined;
    const fake = createFakeEngine({
      platform: 'web',
      actions: ['tap', 'swipe', 'scrollIntoView'],
      scene: (stage) => {
        const result: ScriptedNode = { id: 'result', role: 'status', name: 'Result', text: 'waiting' };
        return [result, {
          id: 'row', role: 'button', name: 'Final row',
          rect: { x: 0, y: 900, width: 100, height: 40 },
          on: (action, row) => {
            // The browser scrolls the row in at once; the page reacts to it later.
            if (action.kind === 'scrollIntoView') {
              row.rect = { x: 0, y: 20, width: 100, height: 40 };
              stage.after(250, () => { result.text = 'in view'; });
            }
            if (action.kind === 'tap') result.text = 'tapped';
          },
        }];
      },
    });
    const executor: StepExecutor = {
      name: 'scroll-into-view',
      async runStep(context) {
        await context.observe();
        await context.actions.scrollUntil('Final row', 'down');
        const screen = await context.observe();
        afterScroll = screen.text;
        await context.actions.tap({ id: nodeIdFor(screen.text, /button "Final row"/u) });
        return { status: 'passed', summary: 'tapped the final row' };
      },
    };
    const project = createProject({ 'tests/scroll.e2e.ts': SUITE });
    try {
      const outcome = await runExisting(project, {
        appUrl: FAKE_APP_URL,
        config: { tests: 'tests/**/*.e2e.ts', targets: [{ name: 'surface', engine: fake.engine, app: FAKE_APP }], agents: { default: { executor } } },
      });
      expect(outcome.exitCode, JSON.stringify(outcome.report.run.errors)).toBe(0);
      expect(afterScroll).toContain('in view');
    } finally {
      project.cleanup();
    }
  });

  /**
   * Runs one step that scrolls to "Final row" on `engine` and returns the
   * code of the error the scroll threw and the code the report gives the
   * step, each undefined when there was none. With `stepTimeout`, the step
   * has that timeout. `interrupt` interrupts the run when it aborts.
   */
  async function scrollToFinalRow(
    engine: ReturnType<typeof createFakeEngine>['engine'],
    options: { readonly actionTimeout?: number; readonly stepTimeout?: number; readonly interrupt?: AbortSignal } = {},
  ): Promise<{ thrown: string | undefined; reported: string | undefined }> {
    let thrown: string | undefined;
    const executor: StepExecutor = {
      name: 'scroll-to-row',
      async runStep(context) {
        await context.observe();
        try {
          await context.actions.scrollUntil('Final row', 'down');
        } catch (cause) {
          if (isE2EError(cause)) thrown = cause.code;
          throw cause;
        }
        return { status: 'passed', summary: 'scrolled' };
      },
    };
    const suite = SUITE.replace(/\n  await expect[^\n]*/u, '');
    const project = createProject({
      'tests/scroll.e2e.ts': options.stepTimeout === undefined ? suite : suite.replace("'reach and tap the final row'", `'reach and tap the final row', { timeout: ${String(options.stepTimeout)} }`),
    });
    try {
      const outcome = await runExisting(project, {
        appUrl: FAKE_APP_URL,
        config: {
          tests: 'tests/**/*.e2e.ts',
          targets: [{ name: 'surface', engine, app: FAKE_APP }],
          agents: { default: { executor } },
          ...(options.actionTimeout === undefined ? {} : { actionTimeout: options.actionTimeout }),
        },
        ...(options.interrupt === undefined ? {} : { runOptions: { interruptSignal: options.interrupt } }),
      });
      const steps = resultByTitle(outcome, 'reaches and taps the row').attempts.at(-1)?.steps ?? [];
      return { thrown, reported: steps.find((step) => step.api === 'agent.act')?.error?.code };
    } finally {
      project.cleanup();
    }
  }

  it('reads the row again when a windowed list remounted it between the look and the scroll into view', async () => {
    let intoView = 0;
    const fake = createFakeEngine({
      platform: 'web',
      actions: ['swipe', 'scrollIntoView'],
      perform: (_ref, action) => {
        if (action.kind !== 'scrollIntoView') return;
        intoView += 1;
        if (intoView === 1) throw engineFailure('NODE_STALE', 'the row was remounted', true);
      },
      scene: () => [{ id: 'row', role: 'button', name: 'Final row', rect: { x: 0, y: 20, width: 100, height: 40 } }],
    });
    expect(await scrollToFinalRow(fake.engine)).toEqual({ thrown: undefined, reported: undefined });
    expect(intoView).toBe(2);
  });

  it('gives the scroll into view at most 10 seconds, and finds a row in view whose scroll runs out of time', async () => {
    const timeouts: number[] = [];
    const fake = createFakeEngine({
      platform: 'web',
      actions: ['swipe', 'scrollIntoView'],
      perform: (_ref, action, call) => {
        if (action.kind !== 'scrollIntoView') return;
        timeouts.push(call.timeoutMs);
        throw engineFailure('OPERATION_TIMEOUT', 'the element was still moving when the time ran out');
      },
      scene: () => [{ id: 'row', role: 'button', name: 'Final row', rect: { x: 0, y: 20, width: 100, height: 40 } }],
    });
    expect(await scrollToFinalRow(fake.engine, { actionTimeout: 30_000 })).toEqual({ thrown: undefined, reported: undefined });
    expect(timeouts).toHaveLength(1);
    expect(timeouts[0]).toBeLessThanOrEqual(10_000);
  });

  it('fails with the step timeout when the step runs out of time during the scroll into view', async () => {
    const fake = createFakeEngine({
      platform: 'web',
      actions: ['swipe', 'scrollIntoView'],
      perform: async (_ref, action, call) => {
        if (action.kind !== 'scrollIntoView') return;
        await new Promise((resolve) => setTimeout(resolve, call.timeoutMs));
        throw engineFailure('OPERATION_TIMEOUT', 'the element was still moving when the time ran out');
      },
      scene: () => [{ id: 'row', role: 'button', name: 'Final row', rect: { x: 0, y: 20, width: 100, height: 40 } }],
    });
    expect(await scrollToFinalRow(fake.engine, { stepTimeout: 1_500 })).toEqual({ thrown: 'STEP_TIMEOUT', reported: 'STEP_TIMEOUT' });
  });

  it('does not accept a row hidden while the engine fails to scroll it into view', async () => {
    let swipes = 0;
    const row: ScriptedNode = { id: 'row', role: 'button', name: 'Final row', rect: { x: 0, y: 20, width: 100, height: 40 } };
    const fake = createFakeEngine({
      platform: 'web',
      actions: ['swipe', 'scrollIntoView'],
      perform: (_ref, action) => {
        if (action.kind === 'swipe') {
          swipes += 1;
          return;
        }
        row.states = { hidden: true };
        throw engineFailure('NOT_ACTIONABLE', 'the element cannot be scrolled into view: it is still moving');
      },
      scene: () => [row],
    });
    expect(await scrollToFinalRow(fake.engine)).toEqual({ thrown: 'LOCATOR_NOT_FOUND', reported: 'LOCATOR_NOT_FOUND' });
    expect(swipes).toBeGreaterThan(0);
  });

  it('fails as cancelled when the run is interrupted while the engine scrolls a row into view', async () => {
    const interrupt = new AbortController();
    const fake = createFakeEngine({
      platform: 'web',
      actions: ['swipe', 'scrollIntoView'],
      perform: (_ref, action) => {
        if (action.kind !== 'scrollIntoView') return;
        interrupt.abort();
        throw engineFailure('OPERATION_TIMEOUT', 'the scroll was cut short');
      },
      scene: () => [{ id: 'row', role: 'button', name: 'Final row', rect: { x: 0, y: 20, width: 100, height: 40 } }],
    });
    expect((await scrollToFinalRow(fake.engine, { interrupt: interrupt.signal })).thrown).toBe('CANCELLED');
  });

  it('scrolls a moving row into view only once while paging toward it from below the viewport', async () => {
    let intoView = 0;
    let swipes = 0;
    const row: ScriptedNode = { id: 'row', role: 'button', name: 'Final row', rect: { x: 0, y: 1_200, width: 100, height: 40 } };
    const fake = createFakeEngine({
      platform: 'web',
      actions: ['swipe', 'scrollIntoView'],
      perform: (_ref, action) => {
        if (action.kind === 'scrollIntoView') {
          intoView += 1;
          throw engineFailure('NOT_ACTIONABLE', 'the element cannot be scrolled into view: it is still moving');
        }
        swipes += 1;
        row.rect = { x: 0, y: swipes >= 2 ? 20 : 900, width: 100, height: 40 };
      },
      scene: () => [row],
    });
    expect(await scrollToFinalRow(fake.engine)).toEqual({ thrown: undefined, reported: undefined });
    expect(intoView).toBe(1);
    expect(swipes).toBe(2);
  });

  it('finds a row in view that keeps moving, when the engine refuses to scroll it into view', async () => {
    const fake = createFakeEngine({
      platform: 'web',
      actions: ['swipe', 'scrollIntoView'],
      perform: (_ref, action) => {
        if (action.kind === 'scrollIntoView') throw engineFailure('NOT_ACTIONABLE', 'the element cannot be scrolled into view: it is still moving', false);
      },
      scene: () => [{ id: 'row', role: 'button', name: 'Final row', rect: { x: 0, y: 20, width: 100, height: 40 } }],
    });
    expect(await scrollToFinalRow(fake.engine)).toEqual({ thrown: undefined, reported: undefined });
  });

  it('pages once more when the scroll into view leaves a row past the edge, as a device does for a row outside any scroll container', async () => {
    let swipes = 0;
    const row: ScriptedNode = { id: 'row', role: 'button', name: 'Final row', appearsAfterSwipes: 1, rect: { x: 0, y: 900, width: 100, height: 40 } };
    const fake = createFakeEngine({
      platform: 'ios',
      actions: ['swipe', 'scrollIntoView'],
      perform: (_ref, action) => {
        if (action.kind !== 'swipe') return;
        swipes += 1;
        if (swipes === 2) row.rect = { x: 0, y: 20, width: 100, height: 40 };
      },
      scene: () => [row],
    });
    expect(await scrollToFinalRow(fake.engine)).toEqual({ thrown: undefined, reported: undefined });
    expect(swipes).toBe(2);
  });

  it.each([
    ['partially inside the viewport', { x: 0, y: 700, width: 100, height: 40 }],
    ['missing a rect', undefined],
  ] satisfies readonly (readonly [string, ScriptedNode['rect']])[])(
    'still waits for the final scrollIntoView operation to change the screen when the row is %s',
    async (_case, rect) => {
      let afterScroll: string | undefined;
      const fake = createFakeEngine({
        platform: 'web',
        actions: ['tap', 'swipe', 'scrollIntoView'],
        measureViewportIntersection: () => ({ intersects: true, ratio: 1 }),
        scene: (stage) => {
          const result: ScriptedNode = { id: 'result', role: 'status', name: 'Result', text: 'waiting' };
          return [result, {
            id: 'row', role: 'button', name: 'Final row',
            ...(rect === undefined ? {} : { rect }),
            on: (action) => {
              if (action.kind === 'scrollIntoView') stage.after(250, () => { result.text = 'in view'; });
              if (action.kind === 'tap') result.text = 'tapped';
            },
          }];
        },
      });
      const executor: StepExecutor = {
        name: 'scroll-into-view',
        async runStep(context) {
          await context.observe();
          await context.actions.scrollUntil('Final row', 'down');
          const screen = await context.observe();
          afterScroll = screen.text;
          await context.actions.tap({ id: nodeIdFor(screen.text, /button "Final row"/u) });
          return { status: 'passed', summary: 'tapped the final row' };
        },
      };
      const project = createProject({ 'tests/scroll.e2e.ts': SUITE });
      try {
        const outcome = await runExisting(project, {
          appUrl: FAKE_APP_URL,
          config: { tests: 'tests/**/*.e2e.ts', targets: [{ name: 'surface', engine: fake.engine, app: FAKE_APP }], agents: { default: { executor } } },
        });
        expect(outcome.exitCode, JSON.stringify(outcome.report.run.errors)).toBe(0);
        expect(afterScroll).toContain('in view');
      } finally {
        project.cleanup();
      }
    },
  );

  it.each([
    ['the engine cannot measure viewport intersection', undefined],
    ['a nested overflow container clips the row partially', { intersects: true, ratio: 0.5 }],
    ['a nested overflow container clips the row completely', { intersects: false, ratio: 0 }],
    ['the engine reports intersection without a full ratio', { intersects: true }],
  ] satisfies readonly (readonly [string, ViewportIntersection | undefined])[])(
    'still waits for the final scrollIntoView operation when the top-level rect fits but %s',
    async (_case, intersection) => {
      let afterScroll: string | undefined;
      const fake = createFakeEngine({
        platform: 'web',
        actions: ['tap', 'swipe', 'scrollIntoView'],
        ...(intersection === undefined ? {} : { measureViewportIntersection: () => intersection }),
        scene: (stage) => {
          const result: ScriptedNode = { id: 'result', role: 'status', name: 'Result', text: 'waiting' };
          return [result, {
            id: 'row', role: 'button', name: 'Final row',
            rect: { x: 0, y: 20, width: 100, height: 40 },
            on: (action) => {
              if (action.kind === 'scrollIntoView') stage.after(250, () => { result.text = 'in view'; });
              if (action.kind === 'tap') result.text = 'tapped';
            },
          }];
        },
      });
      const executor: StepExecutor = {
        name: 'scroll-into-view',
        async runStep(context) {
          await context.observe();
          await context.actions.scrollUntil('Final row', 'down');
          const screen = await context.observe();
          afterScroll = screen.text;
          await context.actions.tap({ id: nodeIdFor(screen.text, /button "Final row"/u) });
          return { status: 'passed', summary: 'tapped the final row' };
        },
      };
      const project = createProject({ 'tests/scroll.e2e.ts': SUITE });
      try {
        const outcome = await runExisting(project, {
          appUrl: FAKE_APP_URL,
          config: { tests: 'tests/**/*.e2e.ts', targets: [{ name: 'surface', engine: fake.engine, app: FAKE_APP }], agents: { default: { executor } } },
        });
        expect(outcome.exitCode, JSON.stringify(outcome.report.run.errors)).toBe(0);
        expect(afterScroll).toContain('in view');
      } finally {
        project.cleanup();
      }
    },
  );

  it('skips scrollIntoView and the change wait via locate + measureViewportIntersection using the located ref, even when locate and observe use separate ref tables', async () => {
    let observations = 0;
    let scrollIntoViewCalls = 0;
    let afterScroll = 0;
    let afterScrollMs = 0;
    const measuredRefIds: string[] = [];
    const result: ScriptedNode = { id: 'result', role: 'status', name: 'Result', text: 'waiting' };
    const fake = createFakeEngine({
      platform: 'custom',
      actions: ['tap', 'swipe', 'scrollIntoView'],
      locate: (expression) => {
        if (expression.kind === 'query' && expression.query.kind === 'role' && expression.query.value.kind === 'string') {
          if (expression.query.value.value === 'status') {
            return [{ ref: { id: 'located-result', revision: '' }, role: 'status', name: 'Result', text: result.text ?? '' }];
          }
          if (expression.query.value.value === 'button') {
            return [{
              ref: { id: 'located-row-ref', revision: '' },
              role: 'button',
              name: 'Final row',
              rect: { x: 0, y: 20, width: 100, height: 40 },
            }];
          }
        }
        return [];
      },
      measureViewportIntersection: (ref) => {
        measuredRefIds.push(ref.id);
        if (ref.id !== 'located-row-ref') {
          throw engineFailure('ENGINE_FAILURE', `unexpected non-located ref ${ref.id}`);
        }
        return { intersects: true, ratio: 1 };
      },
      observe: () => { observations += 1; },
      perform: (_ref, action) => {
        if (action.kind === 'scrollIntoView') scrollIntoViewCalls += 1;
      },
      scene: (stage) => [result, {
        id: 'observed-row-ref', role: 'button', name: 'Final row', appearsAfterSwipes: 1,
        rect: { x: 0, y: 20, width: 100, height: 40 },
        on: (action) => {
          // Simulates an engine whose scrollIntoView fallback centers the row and triggers a delayed update.
          if (action.kind === 'scrollIntoView') stage.after(250, () => { result.text = 'centered'; });
          if (action.kind === 'tap') result.text = 'tapped';
        },
      }],
    });
    const executor: StepExecutor = {
      name: 'scroll-already-in-view',
      async runStep(context) {
        await context.observe();
        await context.actions.scrollUntil('Final row', 'down');
        const started = observations;
        const startedMs = Date.now();
        const screen = await context.observe();
        afterScroll = observations - started;
        afterScrollMs = Date.now() - startedMs;
        await context.actions.tap({ id: nodeIdFor(screen.text, /button "Final row"/u) });
        return { status: 'passed', summary: 'tapped the final row' };
      },
    };
    const project = createProject({ 'tests/scroll.e2e.ts': SUITE });
    try {
      const outcome = await runExisting(project, {
        appUrl: FAKE_APP_URL,
        config: { tests: 'tests/**/*.e2e.ts', targets: [{ name: 'surface', engine: fake.engine, app: FAKE_APP }], agents: { default: { executor } } },
      });
      expect(outcome.exitCode, JSON.stringify(outcome.report.run.errors)).toBe(0);
      expect(measuredRefIds).toEqual(['located-row-ref']);
      expect(scrollIntoViewCalls).toBe(0);
      expect(afterScroll).toBe(2);
      expect(afterScrollMs).toBeLessThan(400);
    } finally {
      project.cleanup();
    }
  });

  it('falls back to anchored filter(role, hasText) when strict role+name locate returns 0 matches for a listitem and skips scrollIntoView via the located ref', async () => {
    let observations = 0;
    let primaryLocateCalls = 0;
    let fallbackLocateCalls = 0;
    let scrollIntoViewCalls = 0;
    let afterScroll = 0;
    let afterScrollMs = 0;
    const measuredRefIds: string[] = [];
    const result: ScriptedNode = { id: 'result', role: 'status', name: 'Result', text: 'waiting' };
    const fake = createFakeEngine({
      platform: 'web',
      actions: ['tap', 'swipe', 'scrollIntoView'],
      locate: (expression) => {
        if (expression.kind === 'query' && expression.query.kind === 'role' && expression.query.value.kind === 'string') {
          if (expression.query.value.value === 'status') {
            return [{ ref: { id: 'located-result', revision: '' }, role: 'status', name: 'Result', text: result.text ?? '' }];
          }
          if (expression.query.value.value === 'listitem' && expression.query.name !== undefined) {
            primaryLocateCalls += 1;
            // Mirrors strict ARIA accname on non-name-from-content roles like listitem.
            return [];
          }
        }
        if (
          expression.kind === 'filter' &&
          expression.source.kind === 'query' &&
          expression.source.query.kind === 'role' &&
          expression.source.query.value.kind === 'string' &&
          expression.source.query.value.value === 'listitem' &&
          expression.hasText?.kind === 'regexp' &&
          expression.hasText.source === '^\\s*Row\\s+12\\s*$' &&
          expression.hasText.flags === ''
        ) {
          fallbackLocateCalls += 1;
          return [{
            ref: { id: 'located-listitem-ref', revision: '' },
            role: 'listitem',
            name: 'Row 12',
            rect: { x: 32, y: 650, width: 640, height: 60 },
          }];
        }
        return [];
      },
      measureViewportIntersection: (ref) => {
        measuredRefIds.push(ref.id);
        if (ref.id !== 'located-listitem-ref') {
          throw engineFailure('ENGINE_FAILURE', `unexpected non-located ref ${ref.id}`);
        }
        return { intersects: true, ratio: 1 };
      },
      observe: () => { observations += 1; },
      perform: (_ref, action) => {
        if (action.kind === 'scrollIntoView') scrollIntoViewCalls += 1;
      },
      scene: (stage) => [result, {
        id: 'observed-listitem-ref', role: 'listitem', name: 'Row 12', text: '', appearsAfterSwipes: 1,
        rect: { x: 32, y: 650, width: 640, height: 60 },
        on: (action) => {
          if (action.kind === 'scrollIntoView') stage.after(250, () => { result.text = 'centered'; });
          if (action.kind === 'tap') result.text = 'tapped';
        },
      }],
    });
    const executor: StepExecutor = {
      name: 'scroll-listitem-fallback',
      async runStep(context) {
        await context.observe();
        await context.actions.scrollUntil('Row 12', 'down');
        const started = observations;
        const startedMs = Date.now();
        const screen = await context.observe();
        afterScroll = observations - started;
        afterScrollMs = Date.now() - startedMs;
        await context.actions.tap({ id: nodeIdFor(screen.text, /listitem "Row 12"/u) });
        return { status: 'passed', summary: 'tapped Row 12' };
      },
    };
    const project = createProject({ 'tests/scroll.e2e.ts': SUITE });
    try {
      const outcome = await runExisting(project, {
        appUrl: FAKE_APP_URL,
        config: { tests: 'tests/**/*.e2e.ts', targets: [{ name: 'surface', engine: fake.engine, app: FAKE_APP }], agents: { default: { executor } } },
      });
      expect(outcome.exitCode, JSON.stringify(outcome.report.run.errors)).toBe(0);
      expect(primaryLocateCalls).toBe(1);
      expect(fallbackLocateCalls).toBe(1);
      expect(measuredRefIds).toEqual(['located-listitem-ref']);
      expect(scrollIntoViewCalls).toBe(0);
      expect(afterScroll).toBe(2);
      expect(afterScrollMs).toBeLessThan(400);
    } finally {
      project.cleanup();
    }
  });

  it.each([
    ['multiple matches', 2],
    ['no matches', 0],
  ] as const)(
    'falls back to scrollIntoView and keeps the change wait when locate returns %s',
    async (_case, matchCount) => {
      let fallbackCalls = 0;
      let measureCalls = 0;
      let scrollIntoViewCalls = 0;
      let afterScroll: string | undefined;
      const result: ScriptedNode = { id: 'result', role: 'status', name: 'Result', text: 'waiting' };
      const fake = createFakeEngine({
        platform: 'web',
        actions: ['tap', 'swipe', 'scrollIntoView'],
        locate: (expression) => {
          if (expression.kind === 'query' && expression.query.kind === 'role' && expression.query.value.kind === 'string') {
            if (expression.query.value.value === 'status') {
              return [{ ref: { id: 'loc-result', revision: '' }, role: 'status', name: 'Result', text: result.text ?? '' }];
            }
            if (expression.query.value.value === 'button') {
              return Array.from({ length: matchCount }, (_entry, idx) => ({
                ref: { id: `loc-row-${String(idx)}`, revision: '' },
                role: 'button',
                name: 'Final row',
                rect: { x: 0, y: 20, width: 100, height: 40 },
              }));
            }
          }
          if (expression.kind === 'filter') {
            fallbackCalls += 1;
            // Returning a match when matchCount > 1 ensures the test fails if ambiguity ever triggers fallback.
            if (matchCount > 1) {
              return [{ ref: { id: 'unexpected-fallback', revision: '' }, role: 'button', name: 'Final row', rect: { x: 0, y: 20, width: 100, height: 40 } }];
            }
          }
          return [];
        },
        measureViewportIntersection: () => {
          measureCalls += 1;
          return { intersects: true, ratio: 1 };
        },
        perform: (_ref, action) => {
          if (action.kind === 'scrollIntoView') scrollIntoViewCalls += 1;
        },
        scene: (stage) => [result, {
          id: 'row', role: 'button', name: 'Final row',
          rect: { x: 0, y: 20, width: 100, height: 40 },
          on: (action) => {
            if (action.kind === 'scrollIntoView') stage.after(250, () => { result.text = 'in view'; });
            if (action.kind === 'tap') result.text = 'tapped';
          },
        }],
      });
      const executor: StepExecutor = {
        name: 'scroll-locate-ambiguous',
        async runStep(context) {
          await context.observe();
          await context.actions.scrollUntil('Final row', 'down');
          const screen = await context.observe();
          afterScroll = screen.text;
          await context.actions.tap({ id: nodeIdFor(screen.text, /button "Final row"/u) });
          return { status: 'passed', summary: 'tapped the final row' };
        },
      };
      const project = createProject({ 'tests/scroll.e2e.ts': SUITE });
      try {
        const outcome = await runExisting(project, {
          appUrl: FAKE_APP_URL,
          config: { tests: 'tests/**/*.e2e.ts', targets: [{ name: 'surface', engine: fake.engine, app: FAKE_APP }], agents: { default: { executor } } },
        });
        expect(outcome.exitCode, JSON.stringify(outcome.report.run.errors)).toBe(0);
        expect(fallbackCalls).toBe(matchCount === 0 ? 1 : 0);
        expect(measureCalls).toBe(0);
        expect(scrollIntoViewCalls).toBe(1);
        expect(afterScroll).toContain('in view');
      } finally {
        project.cleanup();
      }
    },
  );

  it('falls back to scrollIntoView and keeps the change wait without calling locate or measureViewportIntersection for a nested iframe node', async () => {
    let rowLocateCalls = 0;
    let measureCalls = 0;
    let scrollIntoViewCalls = 0;
    let afterScroll: string | undefined;
    const result: ScriptedNode = { id: 'result', role: 'status', name: 'Result', text: 'waiting' };
    const fake = createFakeEngine({
      platform: 'web',
      actions: ['tap', 'swipe', 'scrollIntoView'],
      locate: (expression) => {
        if (expression.kind === 'query' && expression.query.kind === 'role' && expression.query.value.kind === 'string') {
          if (expression.query.value.value === 'status') {
            return [{ ref: { id: 'loc-result', revision: '' }, role: 'status', name: 'Result', text: result.text ?? '' }];
          }
          rowLocateCalls += 1;
        }
        return [];
      },
      measureViewportIntersection: () => {
        measureCalls += 1;
        return { intersects: true, ratio: 1 };
      },
      perform: (_ref, action) => {
        if (action.kind === 'scrollIntoView') scrollIntoViewCalls += 1;
      },
      scene: (stage) => [result, {
        id: 'row', role: 'button', name: 'Final row',
        framePath: ['frame-1'],
        rect: { x: 0, y: 20, width: 100, height: 40 },
        on: (action) => {
          if (action.kind === 'scrollIntoView') stage.after(250, () => { result.text = 'in view'; });
          if (action.kind === 'tap') result.text = 'tapped';
        },
      }],
    });
    const executor: StepExecutor = {
      name: 'scroll-nested-iframe',
      async runStep(context) {
        await context.observe();
        await context.actions.scrollUntil('Final row', 'down');
        const screen = await context.observe();
        afterScroll = screen.text;
        await context.actions.tap({ id: nodeIdFor(screen.text, /button "Final row"/u) });
        return { status: 'passed', summary: 'tapped the final row' };
      },
    };
    const project = createProject({ 'tests/scroll.e2e.ts': SUITE });
    try {
      const outcome = await runExisting(project, {
        appUrl: FAKE_APP_URL,
        config: { tests: 'tests/**/*.e2e.ts', targets: [{ name: 'surface', engine: fake.engine, app: FAKE_APP }], agents: { default: { executor } } },
      });
      expect(outcome.exitCode, JSON.stringify(outcome.report.run.errors)).toBe(0);
      expect(rowLocateCalls).toBe(0);
      expect(measureCalls).toBe(0);
      expect(scrollIntoViewCalls).toBe(1);
      expect(afterScroll).toContain('in view');
    } finally {
      project.cleanup();
    }
  });

  it('falls back to scrollIntoView and skips measureViewportIntersection when locate uniquely returns a matching role+name node at a different box', async () => {
    let measureCalls = 0;
    let scrollIntoViewCalls = 0;
    let afterScroll: string | undefined;
    const result: ScriptedNode = { id: 'result', role: 'status', name: 'Result', text: 'waiting' };
    const fake = createFakeEngine({
      platform: 'web',
      actions: ['tap', 'swipe', 'scrollIntoView'],
      locate: (expression) => {
        if (expression.kind === 'query' && expression.query.kind === 'role' && expression.query.value.kind === 'string') {
          if (expression.query.value.value === 'status') {
            return [{ ref: { id: 'loc-result', revision: '' }, role: 'status', name: 'Result', text: result.text ?? '' }];
          }
          if (expression.query.value.value === 'listitem') {
            // Mirrors a unique global match in another list at a different viewport box.
            return [{
              ref: { id: 'other-list-row', revision: '' },
              role: 'listitem',
              name: 'Row 12',
              rect: { x: 500, y: 20, width: 100, height: 40 },
            }];
          }
        }
        return [];
      },
      measureViewportIntersection: () => {
        measureCalls += 1;
        return { intersects: true, ratio: 1 };
      },
      perform: (_ref, action) => {
        if (action.kind === 'scrollIntoView') scrollIntoViewCalls += 1;
      },
      scene: (stage) => [result, {
        id: 'observed-row', role: 'listitem', name: 'Row 12',
        rect: { x: 20, y: 300, width: 100, height: 40 },
        on: (action) => {
          if (action.kind === 'scrollIntoView') stage.after(250, () => { result.text = 'in view'; });
          if (action.kind === 'tap') result.text = 'tapped';
        },
      }],
    });
    const executor: StepExecutor = {
      name: 'scroll-cross-list-mismatch',
      async runStep(context) {
        await context.observe();
        await context.actions.scrollUntil('Row 12', 'down');
        const screen = await context.observe();
        afterScroll = screen.text;
        await context.actions.tap({ id: nodeIdFor(screen.text, /listitem "Row 12"/u) });
        return { status: 'passed', summary: 'tapped Row 12' };
      },
    };
    const project = createProject({ 'tests/scroll.e2e.ts': SUITE });
    try {
      const outcome = await runExisting(project, {
        appUrl: FAKE_APP_URL,
        config: { tests: 'tests/**/*.e2e.ts', targets: [{ name: 'surface', engine: fake.engine, app: FAKE_APP }], agents: { default: { executor } } },
      });
      expect(outcome.exitCode, JSON.stringify(outcome.report.run.errors)).toBe(0);
      expect(measureCalls).toBe(0);
      expect(scrollIntoViewCalls).toBe(1);
      expect(afterScroll).toContain('in view');
    } finally {
      project.cleanup();
    }
  });

  it('stops probing locate and measureViewportIntersection on subsequent scrollUntil calls in the same session once ratio is omitted', async () => {
    let rowLocateCalls = 0;
    let measureCalls = 0;
    let scrollIntoViewCalls = 0;
    const result: ScriptedNode = { id: 'result', role: 'status', name: 'Result', text: 'waiting' };
    const fake = createFakeEngine({
      platform: 'ios',
      actions: ['tap', 'swipe', 'scrollIntoView'],
      locate: (expression) => {
        if (expression.kind === 'query' && expression.query.kind === 'role' && expression.query.value.kind === 'string') {
          if (expression.query.value.value === 'status') {
            return [{ ref: { id: 'loc-result', revision: '' }, role: 'status', name: 'Result', text: result.text ?? '' }];
          }
          rowLocateCalls += 1;
          return [{
            ref: { id: 'loc-row', revision: '' },
            role: 'button',
            name: 'Final row',
            rect: { x: 0, y: 20, width: 100, height: 40 },
          }];
        }
        return [];
      },
      measureViewportIntersection: () => {
        measureCalls += 1;
        // Mirrors mobile engines that report only `intersects` with no `ratio`.
        return { intersects: true };
      },
      perform: (_ref, action) => {
        if (action.kind === 'scrollIntoView') scrollIntoViewCalls += 1;
      },
      scene: () => [result, {
        id: 'row', role: 'button', name: 'Final row',
        rect: { x: 0, y: 20, width: 100, height: 40 },
        on: (action) => {
          if (action.kind === 'tap') result.text = 'tapped';
        },
      }],
    });
    const executor: StepExecutor = {
      name: 'scroll-no-ratio-cache',
      async runStep(context) {
        await context.observe();
        await context.actions.scrollUntil('Final row', 'down');
        const screen = await context.observe();
        await context.actions.scrollUntil('Final row', 'down');
        await context.actions.tap({ id: nodeIdFor(screen.text, /button "Final row"/u) });
        return { status: 'passed', summary: 'tapped the final row' };
      },
    };
    const project = createProject({ 'tests/scroll.e2e.ts': SUITE });
    try {
      const outcome = await runExisting(project, {
        appUrl: FAKE_APP_URL,
        config: { tests: 'tests/**/*.e2e.ts', targets: [{ name: 'surface', engine: fake.engine, app: FAKE_APP }], agents: { default: { executor } } },
      });
      expect(outcome.exitCode, JSON.stringify(outcome.report.run.errors)).toBe(0);
      expect(rowLocateCalls).toBe(1);
      expect(measureCalls).toBe(1);
      expect(scrollIntoViewCalls).toBe(2);
    } finally {
      project.cleanup();
    }
  });

  it.each([
    ['OPERATION_TIMEOUT', false],
    ['FRAME_NOT_FOUND', true],
    ['FRAME_AMBIGUOUS', false],
    ['NOT_ACTIONABLE', false],
    ['NODE_STALE', true],
    ['UNSUPPORTED_CAPABILITY', false],
  ] satisfies readonly (readonly [EngineErrorCode, boolean])[])(
    'falls back to scrollIntoView and keeps the change wait when visibility confirmation fails recoverably with %s',
    async (code, retryable) => {
      let scrollIntoViewCalls = 0;
      let afterScroll: string | undefined;
      const fake = createFakeEngine({
        platform: 'web',
        actions: ['tap', 'swipe', 'scrollIntoView'],
        measureViewportIntersection: () => {
          throw engineFailure(code, `measurement failed (${code})`, retryable);
        },
        perform: (_ref, action) => {
          if (action.kind === 'scrollIntoView') scrollIntoViewCalls += 1;
        },
        scene: (stage) => {
          const result: ScriptedNode = { id: 'result', role: 'status', name: 'Result', text: 'waiting' };
          return [result, {
            id: 'row', role: 'button', name: 'Final row',
            rect: { x: 0, y: 20, width: 100, height: 40 },
            on: (action) => {
              if (action.kind === 'scrollIntoView') stage.after(250, () => { result.text = 'in view'; });
              if (action.kind === 'tap') result.text = 'tapped';
            },
          }];
        },
      });
      const executor: StepExecutor = {
        name: 'scroll-probe-fallback',
        async runStep(context) {
          await context.observe();
          await context.actions.scrollUntil('Final row', 'down');
          const screen = await context.observe();
          afterScroll = screen.text;
          await context.actions.tap({ id: nodeIdFor(screen.text, /button "Final row"/u) });
          return { status: 'passed', summary: 'tapped the final row' };
        },
      };
      const project = createProject({ 'tests/scroll.e2e.ts': SUITE });
      try {
        const outcome = await runExisting(project, {
          appUrl: FAKE_APP_URL,
          config: { tests: 'tests/**/*.e2e.ts', targets: [{ name: 'surface', engine: fake.engine, app: FAKE_APP }], agents: { default: { executor } } },
        });
        expect(outcome.exitCode, JSON.stringify(outcome.report.run.errors)).toBe(0);
        expect(scrollIntoViewCalls).toBe(1);
        expect(afterScroll).toContain('in view');
      } finally {
        project.cleanup();
      }
    },
  );

  it.each(['CANCELLED', 'ENGINE_FAILURE', 'INVALID_STATE', 'APP_UNREACHABLE'] satisfies readonly EngineErrorCode[])(
    'propagates %s from viewportIntersection without attempting scrollIntoView',
    async (code) => {
      let scrollIntoViewCalls = 0;
      let caught: unknown;
      const fake = createFakeEngine({
        platform: 'web',
        actions: ['tap', 'swipe', 'scrollIntoView'],
        measureViewportIntersection: () => {
          throw engineFailure(code, `terminal failure (${code})`);
        },
        perform: (_ref, action) => {
          if (action.kind === 'scrollIntoView') scrollIntoViewCalls += 1;
        },
        scene: () => [
          { id: 'result', role: 'status', name: 'Result', text: 'waiting' },
          { id: 'row', role: 'button', name: 'Final row', rect: { x: 0, y: 20, width: 100, height: 40 } },
        ],
      });
      const executor: StepExecutor = {
        name: 'scroll-probe-terminal',
        async runStep(context) {
          await context.observe();
          try {
            await context.actions.scrollUntil('Final row', 'down');
          } catch (cause) {
            caught = cause;
            throw cause;
          }
          return { status: 'passed', summary: 'unreachable' };
        },
      };
      const project = createProject({ 'tests/scroll.e2e.ts': SUITE });
      try {
        const outcome = await runExisting(project, {
          appUrl: FAKE_APP_URL,
          config: { tests: 'tests/**/*.e2e.ts', targets: [{ name: 'surface', engine: fake.engine, app: FAKE_APP }], agents: { default: { executor } } },
        });
        expect(outcome.exitCode).not.toBe(0);
        expect(scrollIntoViewCalls).toBe(0);
        expect(caught).toBeDefined();
      } finally {
        project.cleanup();
      }
    },
  );

  it('gives viewportIntersection the full action budget so a delayed persistent reconnection (>500 ms) recovers instead of failing the session', async () => {
    let probeTimeoutMs = 0;
    let reconnected = false;
    let sessionFailed = false;
    let scrollIntoViewCalls = 0;
    let afterScroll: string | undefined;
    const fake = createFakeEngine({
      platform: 'web',
      actions: ['tap', 'swipe', 'scrollIntoView'],
      measureViewportIntersection: async (_ref, call) => {
        probeTimeoutMs = call.timeoutMs;
        // Mirrors AttemptSession persistent CDP recovery: aborting under a shortened
        // timeout permanently poisons the session, whereas the full action budget lets
        // recovery finish and invalidate old refs cleanly.
        await new Promise<void>((resolve, reject) => {
          let timer: ReturnType<typeof setTimeout> | undefined;
          const onAbort = (): void => {
            if (timer !== undefined) clearTimeout(timer);
            sessionFailed = true;
            reject(engineFailure('OPERATION_TIMEOUT', 'CDP recovery timed out'));
          };
          if (call.signal.aborted) {
            onAbort();
            return;
          }
          timer = setTimeout(() => {
            call.signal.removeEventListener('abort', onAbort);
            reconnected = true;
            resolve();
          }, 650);
          call.signal.addEventListener('abort', onAbort, { once: true });
        });
        throw engineFailure('NODE_STALE', 'connection recovered; ref invalidated', true);
      },
      perform: (_ref, action) => {
        if (sessionFailed) throw engineFailure('OPERATION_TIMEOUT', 'session permanently failed after recovery timeout');
        if (action.kind === 'scrollIntoView') scrollIntoViewCalls += 1;
      },
      scene: (stage) => {
        const result: ScriptedNode = { id: 'result', role: 'status', name: 'Result', text: 'waiting' };
        return [result, {
          id: 'row', role: 'button', name: 'Final row',
          rect: { x: 0, y: 20, width: 100, height: 40 },
          on: (action) => {
            if (action.kind === 'scrollIntoView') stage.after(250, () => { result.text = 'in view'; });
            if (action.kind === 'tap') result.text = 'tapped';
          },
        }];
      },
    });
    const executor: StepExecutor = {
      name: 'scroll-delayed-reconnect',
      async runStep(context) {
        await context.observe();
        await context.actions.scrollUntil('Final row', 'down');
        const screen = await context.observe();
        afterScroll = screen.text;
        await context.actions.tap({ id: nodeIdFor(screen.text, /button "Final row"/u) });
        return { status: 'passed', summary: 'tapped the final row' };
      },
    };
    const project = createProject({ 'tests/scroll.e2e.ts': SUITE });
    try {
      const outcome = await runExisting(project, {
        appUrl: FAKE_APP_URL,
        config: { tests: 'tests/**/*.e2e.ts', targets: [{ name: 'surface', engine: fake.engine, app: FAKE_APP }], agents: { default: { executor } } },
      });
      expect(outcome.exitCode, JSON.stringify(outcome.report.run.errors)).toBe(0);
      expect(probeTimeoutMs).toBeGreaterThan(1_000);
      expect(reconnected).toBe(true);
      expect(sessionFailed).toBe(false);
      expect(scrollIntoViewCalls).toBe(1);
      expect(afterScroll).toContain('in view');
    } finally {
      project.cleanup();
    }
  });
});
