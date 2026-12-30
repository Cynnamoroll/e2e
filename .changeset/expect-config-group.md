---
'e2e': patch
'@e2e-dev/core': patch
---

Add an `expect` group in `e2e.config.ts` for the defaults of assertions, `expect.poll`, and `toHaveScreenshot`.

```ts
export default defineConfig({
  expect: {
    timeout: 10_000,
    toPass: { timeout: 10_000 },
    poll: { intervals: [100] },
    toHaveScreenshot: { maxDiffPixelRatio: 0.01 },
  },
});
```

The top-level `assertionTimeout` and `toPass` keys are deprecated and still work. See [expect](https://e2e.com/docs/reference/config#expect).
