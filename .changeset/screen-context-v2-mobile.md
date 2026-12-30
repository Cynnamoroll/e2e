---
'@e2e-dev/mobile': minor
---

**Breaking:** Replace the `device` fixture with `context`, `app`, and `screen`, and take the app in `mobile({ app })`.

#### Migration

```diff
- engine: mobile({ platform: 'ios' }),
- app: { bundleId: 'com.example.shop' },
+ engine: mobile({ platform: 'ios', app: { bundleId: 'com.example.shop' } }),
```

```diff
- test('opens an order', async ({ device, screen }) => {
-   await device.installApp(path);
-   await device.openLink('shopapp://orders/42');
-   await device.setAppearance('dark');
+ test('opens an order', async ({ app, context, screen }) => {
+   await app.install(path);
+   await screen.navigate('shopapp://orders/42');
+   await context.setAppearance('dark');
  });
```

| Removed | Use |
| --- | --- |
| `app.open(path)`, `device.openLink(url)` | `screen.navigate(url)` |
| `device.openApp(id)` | `app.open({ app: id })` |
| `device.closeApp()` | `app.close()` |
| `device.installApp()`, `uninstallApp()`, `isAppInstalled()` | `app.install()`, `app.uninstall()`, `app.isInstalled()` |
| `device.back()`, `locator()`, `viewport()` | the same names on `screen` |
| `device.dismissKeyboard()`, `isKeyboardShown()` | `screen.keyboard.dismiss()`, `screen.keyboard.isShown()` |
| any other `device` method | the same name on `context` |

- Start every test with `app.open()` or `screen.navigate()`. The engine no longer opens the app before the run.
- `app.open({ launchArguments, permissions })` fails with `INVALID_ARGUMENT` while the app runs, unless you add `restart: true`.
- `screen.navigate()` refuses `file:`, `data:`, `javascript:`, and similar schemes.

`@e2e-dev/mobile` now requires `e2e` and `@e2e-dev/core` 0.27.0 or newer. See the [mobile reference](https://e2e.com/docs/reference/mobile).
