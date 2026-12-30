/**
 * Adapted from microsoft/playwright tests/page/page-click-scroll.spec.ts at v1.64.1.
 * Copyright Microsoft Corporation. Licensed under the Apache License 2.0 (see ../app/playwright/LICENSE).
 * Rewritten against the e2e public API: `page.click(selector)` is a locator
 * tap, a `text=` selector a substring `getByText`.
 *
 * Not ported:
 * - should not crash when force-clicking hidden input: e2e tap has no force option.
 * - should not scroll the page when scroll is "none": e2e tap has no scroll option.
 * - should click in-viewport element when scroll is "none": same.
 * - should not scroll nested container when scroll is "none": same.
 * - should not scroll on hover when scroll is "none": same, and a `>>` chain.
 * - should scroll into view display:contents with position: Playwright skips it on Chromium.
 */

import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { content, CROSS, failure } from './helpers.ts';

test.describe('page click scroll', { platforms: ['web'], tags: ['playwright'] }, () => {
  test('should not hit scroll bar', async ({ screen }) => {
    await screen.navigate(content(`
      <style>
        .categories { width: 180px; display: flex; overflow-x: scroll; }
        button { flex: none; height: 28px; }
      </style>
      <div class="categories">
        <button>One</button>
        <button>Two</button>
        <button>Three</button>
        <button onclick="window._clicked=true;">Story</button>
        <button>More</button>
        <button>Items</button>
        <button>Here</button>
      </div>
    `));
    await screen.getByText('Story', { exact: false }).tap({ timeout: 2000 });
    expect(await screen.evaluate('window._clicked')).toBe(true);
  });

  test('should scroll into view display:contents', async ({ screen }) => {
    await screen.navigate(content(`
      <div style="background:red;height:2000px">filler</div>
      <div>
        Example text, and button here:
        <button style="display: contents" onclick="window._clicked=true;">click me</button>
      </div>
    `));
    await screen.getByText('click me', { exact: false }).tap({ timeout: 5000 });
    expect(await screen.evaluate('window._clicked')).toBe(true);
  });

  test('should scroll into view display:contents with a child', async ({ screen }) => {
    await screen.navigate(content(`
      <div style="background:red;height:2000px">filler</div>
      Example text, and button here:
      <button style="display: contents" onclick="window._clicked=true;"><div>click me</div></button>
    `));
    await screen.getByText('click me', { exact: false }).tap({ timeout: 5000 });
    expect(await screen.evaluate('window._clicked')).toBe(true);
  });

  test('should scroll into view span element', async ({ screen }) => {
    await screen.navigate(content(`
      <div id=big style="height: 10000px;"></div>
      <span id=small>foo</span>
    `));
    await screen.locator('#small').scrollIntoView();
    expect(await screen.evaluate<number>('() => window.scrollY')).toBeGreaterThan(9000);
  });

  test('should scroll into view element in iframe', async ({ screen }) => {
    await screen.navigate('/empty.html');
    await screen.navigate(content(`
      <div id=big style="height: 10000px;"></div>
      <iframe src='${CROSS}/input/button.html'></iframe>
    `));
    await screen.frameLocator('iframe').getByRole('button').tap({ timeout: 5000 });
  });

  test('a click in an open popover ignores the overflow of the parents it escapes', async ({ screen }) => {
    await screen.navigate(content(`
      <style>
        body { height: 3000px; }
        .card { position: relative; overflow: hidden; height: 40px; margin-top: 450px; }
        [popover] { position: absolute; top: 500px; left: 8px; margin: 0; }
      </style>
      <div class=card>
        <button popovertarget=menu>More</button>
        <div id=menu popover><button onclick="window.clicked = scrollY">Delete</button></div>
      </div>
    `));
    await screen.getByRole('button', 'More').click();
    await screen.getByRole('button', 'Delete').click();
    expect(await screen.evaluate('[window.clicked, scrollY]')).toEqual([0, 0]);
  });

  test('should scroll instantly on retry when scroll-behavior is smooth', async ({ screen }) => {
    await screen.navigate(content(`
      <style>
        html { scroll-behavior: smooth; }
        body { margin: 0; }
        .spacer { height: 2000px; }
        #header { position: fixed; top: 0; left: 0; right: 0; bottom: 50px; background: rgba(0, 0, 0, 0.1); }
        button { height: 30px; }
      </style>
      <div id="header"></div>
      <div class="spacer"></div>
      <button onclick="window.clicked = true">Target</button>
      <div class="spacer"></div>
      <script>
        window.scrolls = [];
        addEventListener('scroll', () => window.scrolls.push(window.scrollY));
      </script>
    `));
    await screen.locator('button').tap();
    expect(await screen.evaluate('window.clicked')).toBe(true);
    const scrolls = await screen.evaluate<number[]>("() => window['scrolls']");
    expect(scrolls.length).toBeLessThanOrEqual(2);
  });

  test('a tap on an offscreen disabled button fails without scrolling the page', async ({ screen }) => {
    await screen.navigate(content(`
      <div style="height: 3000px"></div>
      <button disabled>Off</button>
    `));
    const error = await failure(() => screen.locator('button').tap({ timeout: 500 }));
    expect(error).toMatchObject({ code: 'ACTION_FAILED' });
    expect(await screen.evaluate('scrollY')).toBe(0);
  });

  for (const writingMode of ['horizontal-tb', 'vertical-rl']) {
    test(`a click below a scroll pane scrolls it only down when the target already fits across (${writingMode})`, async ({ screen }) => {
      await screen.navigate(content(`
        <style>
          #pane { width: 320px; height: 160px; overflow: auto; }
          .row { display: grid; grid-template-columns: 160px 140px 240px; width: 540px; height: 40px; align-items: center; }
          .row button { justify-self: start; writing-mode: ${writingMode}; }
        </style>
        <div id=pane>${Array.from({ length: 12 }, (_, index) => `<div class=row><span>Order ${index + 1}</span><button onclick="window.clicked = this.textContent">Inspect ${index + 1}</button><span>Address</span></div>`).join('')}</div>
      `));
      await screen.getByRole('button', 'Inspect 12').click();
      expect(await screen.evaluate('window.clicked')).toBe('Inspect 12');
      expect(await screen.evaluate('[document.querySelector("#pane").scrollLeft, document.querySelector("#pane").scrollTop > 0]')).toEqual([0, true]);
    });
  }
});
