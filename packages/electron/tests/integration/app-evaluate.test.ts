import { describe, it } from 'vitest';
import { expect } from 'e2e';
import { launchApp, oneWindow } from './app.ts';

describe('app.evaluate', () => {
  it('returns NaN, Infinity, and an object through its toJSON from the main process, refuses a Map result and an argument that JSON cannot represent, and reports an error that the function throws', async () => {
    await using context = await launchApp(oneWindow('<title>Loaded</title>'));
    await context.app.open();

    expect(await context.app.evaluate(() => Number.NaN)).toBe(Number.NaN);
    expect(await context.app.evaluate(() => Number.POSITIVE_INFINITY)).toBe(Number.POSITIVE_INFINITY);
    expect(await context.app.evaluate(() => ({ link: new URL('https://example.com/a') }))).toEqual({ link: 'https://example.com/a' });
    expect(typeof await context.app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0])).toBe('object');
    expect(typeof await context.app.evaluate(({ ipcMain }) => ipcMain.on('e2e-probe', () => undefined))).toBe('object');
    expect(await context.screen.evaluate(() => document.body.dataset)).toEqual({});
    await expect(context.screen.evaluate(() => document.querySelectorAll('title'))).rejects.toMatchObject({ code: 'INVALID_ARGUMENT', message: expect.stringContaining('screen.evaluate: the result is a NodeList') });
    await expect(context.app.evaluate(() => new Map([['a', 1]]))).rejects.toMatchObject({ code: 'INVALID_ARGUMENT', message: expect.stringContaining('app.evaluate: the result is a Map, which is not plain JSON') });

    const cyclic: Record<string, unknown> = {};
    cyclic['self'] = cyclic;

    await expect(context.app.evaluate(() => 1, cyclic)).rejects.toThrow('app.evaluate argument contains a cycle');
    await expect(context.app.evaluate(() => 1, 10n)).rejects.toThrow('app.evaluate argument must be JSON-safe, found bigint');
    await expect(context.app.evaluate(() => 1, { value: Number.POSITIVE_INFINITY })).rejects.toThrow('app.evaluate argument contains a non-finite number');
    await expect(context.app.evaluate(() => 1, { fn: () => 42 })).rejects.toThrow('app.evaluate argument must be JSON-safe, found function');
    await expect(context.app.evaluate(() => 1, { id: 1, extra: undefined })).rejects.toThrow('app.evaluate argument must be JSON-safe, found undefined');
    await expect(context.app.evaluate(() => 1, { at: new Date(0) })).rejects.toThrow('app.evaluate argument must be JSON-safe');

    await expect(context.app.evaluate(() => {
      throw new Error('mine');
    })).rejects.toThrow('app.evaluate: Error: mine');
    await expect(context.app.evaluate(() => {
      throw new Error('config invalid:\n - port is missing\n - host is missing');
    })).rejects.toThrow('app.evaluate: Error: config invalid:\n - port is missing\n - host is missing');
    await expect(context.app.evaluate(() => Promise.reject({ code: 'E_LOCKED', message: 'the file is locked' }))).rejects.toThrow('app.evaluate: the file is locked');
    await expect(context.app.evaluate(() => ({
      toJSON(): never {
        throw new Error('config invalid:\n - port is missing');
      },
    }))).rejects.toThrow('app.evaluate: Error: config invalid:\n - port is missing');
  });
});
