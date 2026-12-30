---
'e2e': patch
'@e2e-dev/core': patch
---

Add `snapshotPathTemplate` to choose where `toHaveScreenshot` stores its files, and `ignoreSnapshots` (or `--ignore-snapshots`) to skip the comparisons.

```ts
export default defineConfig({
  snapshotPathTemplate: '__screenshots__/{testFilePath}/{arg}-{target}{ext}',
  ignoreSnapshots: process.platform !== 'linux',
});
```

See [snapshotPathTemplate](https://e2e.com/docs/reference/config#snapshotpathtemplate).
