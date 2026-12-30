---
'e2e': minor
'@e2e-dev/core': minor
---

**Breaking:** Remove `read()` from the context of agent tools and custom executors.

#### Migration

Check exact CSS in a web test instead. Tools and executors can still call `observe()`.

```diff
- const { style } = await getToolContext(options).read({ id }, { style: ['color'] });
- return style.color;
+ const color = await screen.evaluate(() => getComputedStyle(document.querySelector('[role="alert"]')!).color);
+ expect(color).toBe('rgb(255, 0, 0)');
```

Drop imports of `ExecutorReadOptions` and `ExecutorReadResult`.
