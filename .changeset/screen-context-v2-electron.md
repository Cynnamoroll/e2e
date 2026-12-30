---
'@e2e-dev/electron': minor
---

**Breaking:** Replace the `electron` fixture with `app`, `context`, and `screen`, and take the app in `electron({ app })`.

#### Migration

```diff
- engine: electron(),
- app: { appPath: '.' },
+ engine: electron({ app: { appPath: '.' } }),
```

```diff
- test('opens settings', async ({ electron }) => {
-   await electron.launch({ launchArguments: ['--dev'] });
-   await electron.waitForWindow(() => electron.locator('#settings').tap());
-   await expect(electron).toHaveTitle('Settings');
+ test('opens settings', async ({ app, context, screen }) => {
+   await app.open({ launchArguments: ['--dev'] });
+   const settings = await context.waitForScreen(() => screen.locator('#settings').tap());
+   await expect(settings).toHaveTitle('Settings');
  });
```

| Removed | Use |
| --- | --- |
| `electron.launch(options)` | `app.open(options)` |
| `electron.windows()` | `context.screens()` |
| `electron.window(match)` | `context.waitForScreen(match)` |
| `electron.activeWindow()` | the screen in `context.screens()` whose `isActive()` resolves to `true` |
| `electron.waitForWindow(trigger)` | `context.waitForScreen(trigger)` |
| `electron.evaluate()`, `electron.userDataDir` | `app.evaluate()`, `app.userDataDir` |
| `electron.locator()`, `keyboard`, `mouse`, `waitForURL()` | the same names on `screen` |
| `expect(electron).toHaveClass(locator, name)` | `expect(locator).toHaveClass(name)` |
| `electron.waitForDownload()`, `onDialog()` | the same names on `context` |
| `absolutePath` on a download | `path`, which is now absolute |

- `launchArguments`, `env`, and `cwd` passed to `app.open()` apply to that launch only. They used to stay for the rest of the test.
- `screen.navigate()` fails with `UNSUPPORTED_CAPABILITY`.

`@e2e-dev/electron` now requires `e2e` and `@e2e-dev/core` 0.27.0 or newer. See the [Electron reference](https://e2e.com/docs/reference/electron).
