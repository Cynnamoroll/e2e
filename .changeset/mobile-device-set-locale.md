---
'@e2e-dev/mobile': patch
---

Add `context.setLocale()` for iOS simulators and Android 8.0 or newer, and `context.isLocked()`. The previous locale returns after the test.

```ts
await context.setLocale('fr-FR');
expect(await context.isLocked()).toBe(false);
```

See [context.isLocked](https://e2e.com/docs/reference/mobile#islocked).
