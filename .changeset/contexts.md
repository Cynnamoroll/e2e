---
'e2e': minor
'@e2e-dev/core': minor
---

**Breaking:** Replace the `browser`, `device`, `electron`, and `desktop` fixtures with one `context` fixture, make tests open the app themselves, and pin `screen` to the first tab or window.

- Everything about the running app hangs off `context`: `context.screens()`, `context.waitForScreen()`, `context.storage`, `context.metadata`, and the engine's own methods, such as `context.cookies()` or `context.setPermission()`. `context.platform` narrows the type in a multi-engine config.
- `screen` stays on the first tab or window. It used to follow the active one, so a test that reads a popup through `screen` now reads the page behind it.
- Reading or acting on a screen before `app.open()` or `screen.navigate()`, or after `app.close()`, fails with `APP_NOT_OPEN`.

#### Migration

```diff
- test('pays in the popup', async ({ app, screen, browser }) => {
-   await app.open('/cart');
-   await browser.waitForPopup(() => screen.getByRole('button', 'Pay').tap());
-   await screen.getByRole('button', 'Confirm').tap();
+ test('pays in the popup', async ({ screen, context }) => {
+   await screen.navigate('/cart');
+   const popup = await context.waitForScreen(() => screen.getByRole('button', 'Pay').tap());
+   await popup.getByRole('button', 'Confirm').tap();
  });
```

| Removed | Use |
| --- | --- |
| `app.open(path)` | `screen.navigate(path)` on web and mobile, `app.open()` on Electron and desktop |
| `app.restart()` | `app.open({ restart: true })` |
| `app.clearState()` | `context.storage.clear()`, then `app.open()` |
| `app.back()` | `screen.back()` on web, mobile, and Electron |
| `app.screenshot()` | `screen.screenshot()` |
| `app.startRecording()`, `app.stopRecording()` | `screen.startRecording()`, `screen.stopRecording()` |
| `locator.tapAt(point)` | `locator.tap({ position: point })` |

- `context.waitForScreen()` does not activate the new screen. Call `popup.activate()` before `agent.act()` so the agent works in it.
- `screen` and `context` exist only inside a test. Move setup that used them in `beforeAll` or a worker fixture to `beforeEach` or a test fixture.
- Rename your own fixtures called `context` or `launch`.
- `UNSUPPORTED_ARTIFACT` was removed; catch `UNSUPPORTED_CAPABILITY` instead.

Each engine's changelog lists the replacement for every method of its old fixture. See [Context](https://e2e.com/docs/reference/context).
