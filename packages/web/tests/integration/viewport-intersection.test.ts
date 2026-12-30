import { createServer, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import type { LocatorExpression, NodeRef } from '@e2e-dev/core/engine';
import { web } from '../../src/index.ts';
import { installedExecutable } from '../../src/install.ts';
import { testPage, type TestPage, call, openHandle, startWorker, type OpenedHandle, type AnySurface, type AnyWorker } from '../helpers/harness.ts';

const BOX = 'position: absolute; width: 100px; height: 100px';

const DOCUMENT = `
  <style>body { margin: 0; height: 3000px }</style>
  <div id="inside" style="${BOX}; left: 10px; top: 10px"></div>
  <div id="half-off" style="${BOX}; left: -50px; top: 200px"></div>
  <div id="below" style="${BOX}; left: 10px; top: 2000px"></div>
  <div style="${BOX}; left: 300px; top: 10px; overflow: hidden">
    <div id="half-clipped" style="${BOX}; left: 50px"></div>
    <div id="clipped-out" style="${BOX}; top: 200px"></div>
  </div>
  <div style="${BOX}; left: 500px; top: 10px; overflow: auto">
    <div style="height: 1000px"></div>
    <div id="scrolled-away" style="height: 50px"></div>
  </div>
  <div id="empty" style="position: absolute; left: 10px; top: 400px; width: 0; height: 10px"></div>
  <div id="flat" style="position: absolute; left: 10px; top: 420px; width: 10px; height: 0"></div>
  <div id="no-box" style="display: none"></div>
  <input id="secret" type="password" value="hunter2" style="position: absolute; left: 10px; top: 500px">
  <iframe id="frame" style="${BOX}; left: 700px; top: 10px; border: 0"
    srcdoc="<div id='framed' style='${BOX}; left: 50px; top: 0'></div>"></iframe>
  <iframe id="scriptless" sandbox="allow-same-origin" style="${BOX}; left: 850px; top: -50px; border: 0"
    srcdoc="<div id='framed' style='${BOX}; left: 0; top: 0'></div>"></iframe>
`;

describe('viewport intersection on the web engine', () => {
  const engine = web({ app: { url: 'http://127.0.0.1/' } });
  let worker: AnyWorker;
  let opened: OpenedHandle;
  let handle: AnySurface;
  const signal = new AbortController().signal;
  const operation = call({ signal, timeoutMs: 5_000 });
  let page: TestPage;

  async function locate(selector: string, frame?: string): Promise<NodeRef> {
    const source: LocatorExpression = { kind: 'custom', type: 'selector', value: selector };
    const [node, ...rest] = await handle.locate(frame === undefined ? source : { kind: 'custom', type: 'frame', value: frame, source }, operation);
    expect(rest).toEqual([]);
    return node!.ref;
  }

  const measure = async (selector: string, frame?: string) =>
    handle.measureViewportIntersection(await locate(selector, frame), operation);

  beforeAll(async () => {
    ({ worker } = await startWorker(engine));
    opened = await openHandle(worker);
    handle = opened.handle;
    await handle.navigate({ url: 'about:blank' }, operation);
    page = await testPage(handle);
    await page.setContent(DOCUMENT);
  });

  afterAll(async () => {
    await opened?.close();
    await worker?.dispose({ signal: AbortSignal.timeout(30_000) });
  });

  it('measures the share of the box the viewport and clipping ancestors leave', async () => {
    expect(await measure('#inside')).toEqual({ intersects: true, ratio: 1 });
    expect(await measure('#half-off')).toEqual({ intersects: true, ratio: 0.5 });
    expect(await measure('#below')).toEqual({ intersects: false, ratio: 0 });
    expect(await measure('#half-clipped')).toEqual({ intersects: true, ratio: 0.5 });
    expect(await measure('#clipped-out')).toEqual({ intersects: false, ratio: 0 });
    expect(await measure('#scrolled-away')).toEqual({ intersects: false, ratio: 0 });
    expect(await measure('#framed', '#frame')).toEqual({ intersects: true, ratio: 0.5 });
    expect(await measure('#framed', '#scriptless')).toEqual({ intersects: true, ratio: 0.5 });
  });

  it('reads an element with no box or an empty one as outside', async () => {
    expect(await measure('#empty')).toEqual({ intersects: false, ratio: 0 });
    expect(await measure('#flat')).toEqual({ intersects: false, ratio: 0 });
    expect(await measure('#no-box')).toEqual({ intersects: false, ratio: 0 });
  });

  it('measures a password field like any other element', async () => {
    expect(await measure('#secret')).toEqual({ intersects: true, ratio: 1 });
  });

  it('follows scrolling, and a removed element is stale', async () => {
    const below = await locate('#below');
    await page.evaluate(() => window.scrollTo(0, 1950));
    expect(await handle.measureViewportIntersection(below, operation)).toEqual({ intersects: true, ratio: 1 });
    await page.evaluate(() => window.scrollTo(0, 0));

    await page.evaluate(() => document.getElementById('below')!.remove());
    await expect(handle.measureViewportIntersection(below, operation)).rejects.toMatchObject({ code: 'NODE_STALE' });
  });

  it('reads an element the page replaces every frame as stale, never as outside', async () => {
    await page.evaluate(() => {
      const make = () => {
        const ticker = document.createElement('button');
        ticker.id = 'ticker';
        ticker.textContent = 'Ticker';
        ticker.style.cssText = 'position: fixed; left: 10px; top: 600px';
        return ticker;
      };
      document.body.append(make());
      const swap = () => {
        document.getElementById('ticker')?.replaceWith(make());
        requestAnimationFrame(swap);
      };
      requestAnimationFrame(swap);
    });
    for (let round = 0; round < 5; round += 1) {
      const ticker = await locate('#ticker');
      await expect(handle.measureViewportIntersection(ticker, operation)).rejects.toMatchObject({ code: 'NODE_STALE' });
    }
  });
});

describe.skipIf((await installedExecutable('firefox', process.env, false)) === false)('viewport intersection in a cross-origin frame, in Firefox', () => {
  let server: Server;
  let worker: AnyWorker | undefined;
  let opened: OpenedHandle | undefined;
  let handle: AnySurface;
  const operation = call({ timeoutMs: 10_000 });

  const measure = async (frame: string) => {
    const source: LocatorExpression = { kind: 'custom', type: 'selector', value: 'button' };
    const node = await vi.waitFor(async () => {
      const [found] = await handle.locate({ kind: 'custom', type: 'frame', value: frame, source }, operation);
      if (found === undefined) throw new Error(`the button in ${frame} is not there yet`);
      return found;
    }, { timeout: 10_000 });
    return handle.measureViewportIntersection(node.ref, operation);
  };

  beforeAll(async () => {
    server = createServer((request, response) => {
      const other = `http://localhost:${String((server.address() as AddressInfo).port)}/framed`;
      const frame = (id: string) => `<iframe id="${id}" src="${other}" style="width: 200px; height: 100px; border: 0"></iframe>`;
      response.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }).end(request.url === '/framed'
        ? '<body style="margin: 0"><button style="position: absolute; left: 0; top: 60px; width: 50px; height: 20px">Pay</button>'
        : `<body style="margin: 0">${frame('shown')}<div style="height: 40px; overflow: hidden">${frame('clipped')}</div><div style="height: 3000px"></div>${frame('below')}`);
    });
    await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
    const url = `http://127.0.0.1:${String((server.address() as AddressInfo).port)}/`;
    ({ worker } = await startWorker({ browser: 'firefox', app: { url } }));
    opened = await openHandle(worker);
    handle = opened.handle;
    await handle.navigate({ url }, operation);
  }, 60_000);

  afterAll(async () => {
    await opened?.close();
    await worker?.dispose({ signal: AbortSignal.timeout(30_000) });
    server.closeAllConnections();
    await new Promise<void>((resolve) => server.close(() => resolve()));
  });

  it('counts what the page around the frame leaves of the viewport', async () => {
    expect(await measure('#shown')).toEqual({ intersects: true, ratio: 1 });
    expect(await measure('#clipped')).toEqual({ intersects: false, ratio: 0 });
    expect(await measure('#below')).toEqual({ intersects: false, ratio: 0 });
  });
});
