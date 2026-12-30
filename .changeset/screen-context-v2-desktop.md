---
'@e2e-dev/desktop': minor
---

**Breaking:** Replace the `desktop` fixture with `app`, `context`, and `screen`, and take the app in `desktop({ app })`.

#### Migration

```diff
- engine: desktop(),
- app: { bundleId: 'com.example.notes' },
+ engine: desktop({ app: { bundleId: 'com.example.notes' } }),
```

```diff
- test('opens settings', async ({ desktop, screen }) => {
-   await desktop.waitForWindow(() => screen.getByText('Settings').tap());
-   await desktop.keyboard.press('Escape');
-   await desktop.closeApp();
+ test('opens settings', async ({ app, context, screen }) => {
+   await app.open();
+   const settings = await context.waitForScreen(() => screen.getByText('Settings').tap());
+   await settings.keyboard.press('Escape');
+   await app.close();
  });
```

| Removed | Use |
| --- | --- |
| `desktop.windows()` | `context.screens()` |
| `desktop.window({ title })` | `context.waitForScreen({ title })` |
| `desktop.waitForWindow(trigger)` | `context.waitForScreen(trigger)` |
| `desktop.keyboard` | `screen.keyboard` |
| `desktop.closeApp()` | `app.close()` |
| `desktop.platform` | `context.platform` |

`@e2e-dev/desktop` now requires `e2e` and `@e2e-dev/core` 0.27.0 or newer. See the [desktop reference](https://e2e.com/docs/reference/desktop).
