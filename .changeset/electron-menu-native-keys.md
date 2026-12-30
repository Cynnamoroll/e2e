---
'@e2e-dev/electron': patch
---

Add `app.menu` to read and click the macOS menu bar, and `{ native: true }` to send a key through the system.

```ts
await app.menu.click(['File', 'Save']);
await screen.keyboard.press('Meta+s', { native: true });
```

Both need macOS Accessibility permission. See the [Electron reference](https://e2e.com/docs/reference/electron).
