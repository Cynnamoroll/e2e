---
'e2e': patch
'@e2e-dev/core': patch
'@e2e-dev/web': patch
'@e2e-dev/electron': patch
---

Add the `fullPage`, `clip`, `maskRegions`, and `scale` options to `toHaveScreenshot`. `screen.screenshot()` takes `fullPage` and `clip` too.

```ts
await expect(screen).toHaveScreenshot('dashboard.png', {
  fullPage: true,
  maskRegions: [{ x: 420, y: 120, width: 300, height: 180 }],
});
await expect(screen.getByRole('button', 'Pay')).toHaveScreenshot('pay.png', { scale: 'device' });
```

`fullPage` works on web and Electron. See [Screenshot options](https://e2e.com/docs/reference/expect#screenshot-options).
