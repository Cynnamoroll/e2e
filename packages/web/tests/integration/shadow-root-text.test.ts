import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import type { LocatorExpression } from '@e2e-dev/core/engine';
import { startFixtureApp, type FixtureApp } from '../helpers/fixture-app.ts';
import { testPage, call, openHandle, startWorker, type OpenedHandle, type AnySurface, type AnyWorker } from '../helpers/harness.ts';
import { installedExecutable } from '../../src/install.ts';

const PAGE = `
  <cart-total data-testid="total"></cart-total>
  <ul><li data-testid="row">Shipping <shipping-cost></shipping-cost></li></ul>
  <card-frame data-testid="card"><span>Slotted</span></card-frame>
  <plain-host data-testid="unslotted"><span>Never shown</span></plain-host>
  <closed-total data-testid="closed"></closed-total>
  <p data-testid="separated">Shared by<x-gap></x-gap><span>Mina</span></p>
  <p data-testid="flagged">Urgent<svg style="display: block" width="9" height="9"></svg>High <shipping-cost></shipping-cost></p>
  <p data-testid="wrapped" style="width: 60px"><a>Terms</a> <a>Policy</a> <shipping-cost></shipping-cost></p>
  <p data-testid="tight">Save<x-gap style="display: inline-block"><i></i></x-gap>All</p>
  <label data-testid="plan">Plan<select><option>Standard</option></select> <shipping-cost></shipping-cost></label>
  <label data-testid="empty-plan">Plan<select></select>ned <shipping-cost></shipping-cost></label>
  <label data-testid="plain-plan">Plan<select><option>Standard</option></select></label>
  <label data-testid="hidden-plan">Plan<select style="visibility: hidden"><option>Standard</option></select> <shipping-cost></shipping-cost></label>
  <label data-testid="hidden-plain-plan">Plan<select style="visibility: hidden"><option>Standard</option></select></label>
  <button data-testid="save" style="text-transform: uppercase">Save<br>all <x-icon></x-icon></button>
  <article data-testid="schedule">From<span style="display: inline-block"><b style="display: block">Kyoto</b><time style="display: block">09:00</time></span>JST <x-icon></x-icon></article>
  <section data-testid="rent"><span style="display: table-cell">$1800</span>/mo <x-icon></x-icon></section>
  <table data-testid="grid"><tr><td>a</td><!----><td>b <x-icon></x-icon></td></tr><!----><tr><td>c</td></tr></table>
  <button data-testid="localized" lang="ja" style="text-transform: capitalize">日本語help don't _id «&#x202f;bonjour&#x202f;» <span>ab_</span>test <span>日本語</span>help <x-icon></x-icon></button>
  <p data-testid="formula">Copay <math><mn>25</mn><mo>+</mo><mn>10</mn></math> USD <shipping-cost></shipping-cost></p>
  <h2 data-testid="dutch" lang="nl" style="text-transform: capitalize">ijsselmeer <x-icon></x-icon></h2>
  <p data-testid="masked" style="-webkit-text-security: disc">AB123456<x-icon></x-icon></p>
  <div data-testid="masked-card" style="-webkit-text-security: disc">
    <div>AB12</div>
    <div><x-icon></x-icon></div>
  </div>
  <style>.intro::first-line { text-transform: uppercase }</style>
  <p data-testid="intro" class="intro" style="white-space: pre-line">How to export
data <x-icon></x-icon></p>
  <div data-testid="intro-slot"><intro-slot>How to export
data</intro-slot></div>
  <p data-testid="intro-host" class="intro"><plain-host></plain-host><br>data <x-icon></x-icon></p>
  <p data-testid="intro-abs" class="intro" style="position: relative; white-space: pre-line; margin: 0 0 60px"><span style="position: absolute; top: 40px">zz</span>How to export
data <x-icon></x-icon></p>
  <p data-testid="intro-contents" class="intro" style="white-space: pre-line"><span style="display: contents; position: absolute">How to export</span>
data <x-icon></x-icon></p>
  <style>.lead::first-letter { text-transform: uppercase } .noted::before { content: "note: " } .shout { text-transform: uppercase } .shout::first-letter { text-transform: none }</style>
  <p data-testid="lead" class="lead">"paid <x-icon></x-icon></p>
  <p data-testid="noted" class="lead noted">paid <x-icon></x-icon></p>
  <p data-testid="shout" class="shout">paid <x-icon></x-icon></p>
  <p data-testid="boxed" class="lead"><button>paid</button> <x-icon></x-icon></p>
  <p data-testid="nested" class="shout"><span>paid <x-icon></x-icon></span></p>
  <p data-testid="prefixed" class="lead"><span class="noted">paid <x-icon></x-icon></span></p>
  <p data-testid="broken" class="lead"><br>paid <x-icon></x-icon></p>
  <drop-down data-testid="menu"><div>Delete item</div></drop-down>
  <details data-testid="folded"><summary>More</summary><p data-testid="inside">Folded <x-icon></x-icon></p></details>
  <div contenteditable data-testid="editor"><div>A   B</div><x-icon></x-icon></div>
  <details data-testid="bare">Bare <x-icon></x-icon></details>
  <div data-testid="skipped" style="content-visibility: hidden">Skipped <x-icon></x-icon></div>
  <article data-testid="gallery">Trail pack<x-icon></x-icon><noscript><img src="pack.jpg" alt="Trail pack"></noscript></article>
  <fwd-outer data-testid="forwarded">Forwarded</fwd-outer>
  <form lang="tr">
    <input type="hidden" name="getAttribute">
    <up-case data-testid="cased">istanbul</up-case>
  </form>
  <veil-box data-testid="veiled">Veiled</veil-box>
  <div data-testid="fare">$<div hidden="until-found">Coupon</div>120 <x-icon></x-icon></div>
  <h2 data-testid="replies">Replies<div style="visibility: hidden; position: absolute">Mark all read</div>: 3 <x-icon></x-icon></h2>
  <p data-testid="pin">JR<svg width="16" height="16"><circle cx="8" cy="8" r="6"/><text visibility="hidden">Kyoto</text></svg>12 <shipping-cost></shipping-cost></p>
  <p data-testid="plain" style="text-transform: capitalize">ab<x-empty></x-empty>cd  ef<br>gh <svg><text>Label</text></svg></p>
  <p data-testid="chart"><svg><text style="text-transform: uppercase"><title>Seat</title><desc>Row</desc>Shown<tspan style="display: none">Hidden</tspan><tspan style="text-transform: lowercase"> Mon</tspan></text></svg> <shipping-cost></shipping-cost></p>
  <p data-testid="map"><svg width="200" height="40"><switch><text y="30" systemLanguage="zz">Maisons</text><text y="30">Homes</text></switch></svg> <shipping-cost></shipping-cost></p>
  <script>
    const attach = (tag, html, mode = 'open') => document.querySelectorAll(tag).forEach((host) => { host.attachShadow({ mode }).innerHTML = html; });
    attach('cart-total', '<style>p { margin: 0 }</style><p>Total: <b>$5.00</b></p><p style="display:none">Hidden</p>');
    attach('shipping-cost', '<b>$4.00</b>');
    attach('x-gap', ' <slot></slot> ');
    attach('card-frame', '<i>Before </i><slot>Fallback</slot><i> after</i>');
    attach('plain-host', '<i>Only shadow</i>');
    attach('closed-total', '<p>Closed total</p>', 'closed');
    attach('intro-slot', '<style>p::first-line { text-transform: uppercase }</style><p style="white-space: pre-line; margin: 0"><slot></slot><b>*</b></p>');
    attach('x-icon', '<svg width="8" height="8"></svg><b>*</b>');
    attach('x-empty', '<svg width="8" height="8"></svg>');
    attach('drop-down', '<b>Menu</b><div style="display:none"><slot></slot></div>');
    attach('fwd-outer', '<div style="display:none"><fwd-inner><slot></slot></fwd-inner></div>');
    document.querySelector('fwd-outer').shadowRoot.querySelector('fwd-inner').attachShadow({ mode: 'open' }).innerHTML = '<slot></slot>';
    attach('up-case', '<b style="text-transform: uppercase"><slot></slot></b>');
    attach('veil-box', '<span style="visibility: hidden"><slot></slot></span>');
  </script>
`;

function byTestId(value: string, hasText?: string): LocatorExpression {
  const source: LocatorExpression = { kind: 'query', query: { kind: 'testId', value: { kind: 'string', value, exact: true } } };
  return hasText === undefined ? source : { kind: 'filter', source, hasText: { kind: 'string', value: hasText, exact: false } };
}

describe('text an open shadow root renders', () => {
  let app: FixtureApp;
  let worker: AnyWorker | undefined;
  let opened: OpenedHandle | undefined;
  let handle: AnySurface;
  const op = call({ timeoutMs: 30_000 });
  const texts = (expression: LocatorExpression) =>
    handle.locate(expression, op).then((nodes) => nodes.map((node) => (node.text ?? '').replace(/\s+/g, ' ').trim()));

  beforeAll(async () => {
    app = await startFixtureApp();
    ({ worker } = await startWorker({ app: { url: app.url } }));
    opened = await openHandle(worker);
    handle = opened.handle;
    await handle.navigate({ url: `${app.url}/login` }, op);
    await (await testPage(handle)).setContent(PAGE);
  });

  afterAll(async () => {
    await opened?.close();
    await worker?.dispose({ signal: AbortSignal.timeout(30_000) });
    await app.close();
  });

  it('reads a host and an element around one with the root in place, and only what the root renders', async () => {
    expect(await texts(byTestId('total'))).toEqual(['Total: $5.00']);
    expect(await texts(byTestId('row'))).toEqual(['Shipping $4.00']);
    expect(await texts(byTestId('card'))).toEqual(['SlottedBefore after']);
    expect(await texts(byTestId('unslotted'))).toEqual(['Only shadow']);
    expect(await texts(byTestId('separated'))).toEqual(['Shared by Mina']);
    expect(await texts(byTestId('flagged'))).toEqual(['Urgent High $4.00']);
    expect(await texts(byTestId('tight'))).toEqual(['SaveAll']);
    expect(await texts(byTestId('wrapped'))).toEqual(['Terms Policy $4.00']);
    expect(await texts(byTestId('plan'))).toEqual(['Plan Standard $4.00']);
    expect(await texts(byTestId('empty-plan'))).toEqual(['Planned $4.00']);
    expect(await texts(byTestId('hidden-plan'))).toEqual(['Plan $4.00']);
  });

  it('keeps reading an element around a host as innerText does: its case, its masking, its line breaks, and no slot the root hides', async () => {
    expect(await texts(byTestId('save'))).toEqual(['SAVE ALL *']);
    expect(await texts(byTestId('schedule'))).toEqual(['From Kyoto 09:00 JST *']);
    expect(await texts(byTestId('rent'))).toEqual(['$1800/mo *']);
    expect(await texts(byTestId('grid'))).toEqual(['a b * c']);
    expect(await texts(byTestId('localized'))).toEqual(["日本語Help Don't _Id « Bonjour » Ab_Test 日本語help *"]);
    expect(await texts(byTestId('formula'))).toEqual(['Copay 25 + 10 USD $4.00']);
    expect(await texts(byTestId('dutch'))).toEqual(['IJsselmeer *']);
    expect(await texts(byTestId('masked'))).toEqual(['•••••••••']);
    expect(await texts(byTestId('masked-card'))).toEqual(['•••• •']);
    expect(await texts(byTestId('intro'))).toEqual(['HOW TO EXPORT data *']);
    expect(await texts(byTestId('intro-slot'))).toEqual(['HOW TO EXPORT data *']);
    expect(await texts(byTestId('intro-host'))).toEqual(['ONLY SHADOW data *']);
    expect(await texts(byTestId('intro-abs'))).toEqual(['zz HOW TO EXPORT data *']);
    expect(await texts(byTestId('intro-contents'))).toEqual(['HOW TO EXPORT data *']);
    expect(await texts(byTestId('lead'))).toEqual(['"Paid *']);
    expect(await texts(byTestId('noted'))).toEqual(['paid *']);
    expect(await texts(byTestId('shout'))).toEqual(['pAID *']);
    expect(await texts(byTestId('boxed'))).toEqual(['paid *']);
    expect(await texts(byTestId('nested'))).toEqual(['pAID *']);
    expect(await texts(byTestId('prefixed'))).toEqual(['paid *']);
    expect(await texts(byTestId('broken'))).toEqual(['paid *']);
    expect(await texts(byTestId('menu'))).toEqual(['Menu']);
  });

  it('leaves out what innerText leaves out around a host, and cases what it keeps: a folded details body, skipped content, text a slot hides or restyles, line breaks of a hidden block, and SVG runs without their title or desc', async () => {
    expect(await texts(byTestId('folded'))).toEqual(['More']);
    expect(await texts(byTestId('inside'))).toEqual(['']);
    expect(await texts(byTestId('bare'))).toEqual(['']);
    expect(await texts(byTestId('skipped'))).toEqual(['']);
    expect(await texts(byTestId('gallery'))).toEqual(['Trail pack*']);
    expect(await texts(byTestId('forwarded'))).toEqual(['']);
    expect(await texts(byTestId('cased'))).toEqual(['İSTANBUL']);
    expect(await texts(byTestId('veiled'))).toEqual(['']);
    expect(await texts(byTestId('fare'))).toEqual(['$120 *']);
    expect(await texts(byTestId('replies'))).toEqual(['Replies: 3 *']);
    expect(await texts(byTestId('pin'))).toEqual(['JR12 $4.00']);
    expect(await texts(byTestId('chart'))).toEqual(['SHOWN mon $4.00']);
    expect(await texts(byTestId('map'))).toEqual(['Homes $4.00']);
  });

  it('returns innerText unchanged when the open root under an element renders no text', async () => {
    const innerText = await (await testPage(handle)).evaluate(() => document.querySelector<HTMLElement>('[data-testid="plain"]')?.innerText);
    expect((await handle.locate(byTestId('plain'), op)).map((node) => node.text)).toEqual([innerText]);
  });

  it('keeps an editor\'s value as innerText reads it, spaces collapsed and no line added around a block', async () => {
    expect((await handle.locate(byTestId('editor'), op)).map((node) => node.value)).toEqual(['A B']);
  });

  it('agrees with filter({ hasText }) on an open root and on a closed one', async () => {
    expect(await texts(byTestId('total', '$5.00'))).toEqual(['Total: $5.00']);
    expect(await texts(byTestId('closed'))).toEqual(['']);
    expect(await texts(byTestId('closed', 'Closed total'))).toEqual([]);
  });
});

describe.skipIf((await installedExecutable('firefox', process.env, false)) === false)('the options of a select, in Firefox', () => {
  let app: FixtureApp;
  let worker: AnyWorker | undefined;
  let opened: OpenedHandle | undefined;
  let handle: AnySurface;
  const op = call({ timeoutMs: 30_000 });
  const texts = (expression: LocatorExpression) =>
    handle.locate(expression, op).then((nodes) => nodes.map((node) => (node.text ?? '').replace(/\s+/g, ' ').trim()));

  beforeAll(async () => {
    app = await startFixtureApp();
    ({ worker } = await startWorker({ browser: 'firefox', app: { url: app.url } }));
    opened = await openHandle(worker);
    handle = opened.handle;
    await handle.navigate({ url: `${app.url}/login` }, op);
    await (await testPage(handle)).setContent(PAGE);
  }, 60_000);

  afterAll(async () => {
    await opened?.close();
    await worker?.dispose({ signal: AbortSignal.timeout(30_000) });
    await app.close();
  });

  it('reads them inside a label as Chromium does, with and without an open root beside the select, and not when the select is hidden', async () => {
    expect(await texts(byTestId('plan'))).toEqual(['Plan Standard $4.00']);
    expect(await texts(byTestId('plain-plan'))).toEqual(['Plan Standard']);
    expect(await texts(byTestId('hidden-plan'))).toEqual(['Plan $4.00']);
    expect(await texts(byTestId('hidden-plain-plan'))).toEqual(['Plan']);
  });
});
