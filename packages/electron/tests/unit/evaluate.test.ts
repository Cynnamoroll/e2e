import { runInNewContext } from 'node:vm';
import { describe, expect, it } from 'vitest';
import { functionSource, plainData } from '../../src/evaluate.ts';

describe('functionSource', () => {
  it('keeps a function that is an expression, and puts the keyword back on a shorthand method', () => {
    const methods = {
      plain() {
        return 1;
      },
      async later() {
        return await Promise.resolve(2);
      },
      async: (value: number) => value,
    };
    expect(functionSource(() => 1, 'app.evaluate')).toBe('() => 1');
    expect(functionSource(methods.async, 'app.evaluate')).toBe('(value) => value');
    expect(functionSource(methods.plain, 'app.evaluate')).toMatch(/^function plain\(\)/);
    expect(functionSource(methods.later, 'app.evaluate')).toMatch(/^async function later\(\)/);
    expect(functionSource(function named() {}, 'app.evaluate')).toMatch(/^function named\(\)/);
  });

  it('refuses a function with no source of its own', () => {
    expect(() => functionSource(Math.max, 'app.evaluate')).toThrow(/cannot be sent as source text/);
  });
});

describe('plainData', () => {
  it('keeps plain data as it is', () => {
    const value = { name: 'ada', tags: ['a', 'b'], nested: { count: 2, on: true, none: null } };
    expect(plainData(value)).toEqual(value);
    expect(plainData('text')).toBe('text');
    expect(plainData(undefined)).toBeUndefined();
    expect(plainData(JSON.parse('{"__proto__":{"x":1},"y":2}'))).toEqual(JSON.parse('{"__proto__":{"x":1},"y":2}'));
  });

  it('leaves out functions and symbols, and keeps an array\'s positions', () => {
    expect(plainData({ run: () => 1, id: Symbol('id'), kept: 1 })).toEqual({ kept: 1 });
    expect(plainData([1, () => 2, 3])).toEqual([1, null, 3]);
    expect(plainData(() => 1)).toBeUndefined();
  });

  it('cuts a reference back to an object that holds it, and keeps one object held twice', () => {
    const timer: Record<string, unknown> = { delay: 50 };
    timer['self'] = timer;
    timer['list'] = { head: timer, size: 1 };
    expect(plainData(timer)).toEqual({ delay: 50, list: { size: 1 } });
    const shared = { x: 1 };
    expect(plainData({ a: shared, b: shared })).toEqual({ a: { x: 1 }, b: { x: 1 } });
    class Node {
      parent: Node | undefined;
      child: Node | undefined;
      constructor(readonly name: string) {}
      toJSON(): Record<string, unknown> {
        return { name: this.name, parent: this.parent, child: this.child };
      }
    }
    const parent = new Node('parent');
    parent.child = new Node('child');
    parent.child.parent = parent;
    expect(plainData(parent)).toEqual({ name: 'parent', child: { name: 'child' } });
  });

  it('sends a value with toJSON as what toJSON returns, a bigint as its digits, and skips a getter that throws', () => {
    const value = {
      at: new Date('2026-01-02T03:04:05.000Z'),
      link: [new URL('https://example.com/a')],
      big: 12345678901234567890n,
      get broken(): never {
        throw new Error('no');
      },
    };
    expect(plainData(value)).toEqual({ at: '2026-01-02T03:04:05.000Z', link: ['https://example.com/a'], big: '12345678901234567890' });
    expect(plainData({ model: new (class Model {
      x = 1;
      toJSON(): this {
        return this;
      }
    })() })).toEqual({ model: { x: 1 } });
  });

  it('refuses a class instance with no toJSON that would lose its data, names where it is, and keeps the fields of any other without what they would lose', () => {
    expect(() => plainData(new Map([['a', 1]]))).toThrow('is a Map, which is not plain JSON');
    expect(() => plainData({ items: [1, new Set([2])] })).toThrow('holds a Set at .items[1]');
    expect(() => plainData({
      get failure() {
        return new Error('boom');
      },
    })).toThrow('holds an Error at .failure');
    expect(() => plainData({ cause: Object.assign(new Error('locked'), { code: 'E_LOCKED' }) })).toThrow('holds an Error at .cause');
    expect(() => plainData({ cause: runInNewContext('Object.assign(new Error("locked"), { code: "E_LOCKED" })') as unknown })).toThrow('holds an Error at .cause');
    expect(() => plainData(new (class Greeter {
      greet(): string {
        return 'hi';
      }
    })())).toThrow('is a Greeter');
    expect(plainData(new (class Emitter {
      delay = 50;
      handlers = new Map([['x', 1]]);
      list = [new Set([1])];
    })())).toEqual({ delay: 50, list: [null] });
    expect(() => plainData({ form: new (class Form {
      field = new Map([['a', 1]]);
    })() })).toThrow('holds a Form at .form');
    expect(plainData([Object.create(null) as object, { nested: Object.assign(Object.create(null) as object, { x: 1 }) }])).toEqual([{}, { nested: { x: 1 } }]);
  });
});
