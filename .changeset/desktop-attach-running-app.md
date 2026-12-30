---
'@e2e-dev/desktop': patch
---

Add `desktop({ attach: true })` to test a macOS app that is already running, without quitting it at the end.

```ts
desktop({ attach: true, app: { bundleId: 'com.apple.finder' } });
```

See the [desktop reference](https://e2e.com/docs/reference/desktop).
