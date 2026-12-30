---
'e2e': patch
'@e2e-dev/core': patch
---

Add a `targets` option to `test()` and `describe()`, and `tests`, `grep`, and `grepInvert` to config targets, to choose which tests run on which target.

```ts
test('two users', { targets: ['chromium'] }, async ({ screen }) => {
  /* ... */
});
```

Tests in one file can share a title when their `targets` or `platforms` do not overlap. See [Targets](https://e2e.com/docs/reference/config#targets).
