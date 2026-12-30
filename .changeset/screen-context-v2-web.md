---
'@e2e-dev/web': minor
---

**Breaking:** Replace the `browser` fixture with `context` and `screen`, and take the app in `web({ app })`.

#### Migration

```diff
- engine: web({ basicAuth, headers, webmcp: true }),
- app: { url: 'http://localhost:3000' },
+ engine: web({ app: { url: 'http://localhost:3000', basicAuth, headers }, webMcp: true }),
```

```diff
- test('exports a report', async ({ app, browser, screen }) => {
-   await app.open('/reports');
-   await browser.locator('#export').tap();
-   await expect(browser).toHaveURL('/reports/export');
-   await browser.waitForDownload(() => screen.getByRole('button', 'Confirm').tap());
+ test('exports a report', async ({ context, screen }) => {
+   await screen.navigate('/reports');
+   await screen.locator('#export').tap();
+   await expect(screen).toHaveURL('/reports/export');
+   await context.waitForDownload(() => screen.getByRole('button', 'Confirm').tap());
  });
```

| Removed | Use |
| --- | --- |
| `app.open(path)`, `browser.goto(path)` | `screen.navigate(path)` |
| `browser.locator()`, `frameLocator()`, `evaluate()`, `url()`, `title()`, `waitForURL()`, `reload()`, `back()`, `forward()`, `keyboard`, `mouse` | the same names on `screen` |
| `browser.tabs()` | `context.screens()` |
| `browser.waitForPopup(trigger)` | `context.waitForScreen(trigger)` |
| `browser.newTab()` | `context.newScreen()` |
| `expect(browser).toHaveURL()`, `toHaveTitle()` | `expect(screen).toHaveURL()`, `toHaveTitle()` |
| `expect(browser).toHaveClass(locator, name)` | `expect(locator).toHaveClass(name)` |
| `browser.webmcp`, `web({ webmcp })` | `screen.webMcp`, `web({ webMcp })` |
| `browser.name`, `browser.version` | `context.metadata.browser`, `context.metadata.version` |
| `absolutePath` on a download | `path`, which is now absolute |
| any other `browser` method | the same name on `context` |

- `screen.frameLocator()` returns a `FrameScreen` that extends `ScreenQueries` instead of `Screen`, so viewport methods like `tapAt()`, `swipe()`, and `screenshot()` no longer exist on the frame scope. Use the parent `screen` for viewport input and locators inside the frame for element actions or screenshots.
- `WebResponse` and `PageResponse` now require `ok` and `statusText` fields.
- `screen.navigate()` resolves at `DOMContentLoaded`. Pass `{ waitUntil: 'load' }` for the old default of `browser.goto()`.
- `app.open()` opens the first tab at `app.url`, and only activates it when it is already open. Use `screen.navigate('/')` to go home.
- `context.waitForRequest()`, `waitForResponse()`, and `waitForDownload()` listen across all tabs.
- `app.basicAuth.password` is a plain string or `undefined`, not `secrets.get()`. e2e redacts it for you.

`@e2e-dev/web` now requires `e2e` and `@e2e-dev/core` 0.27.0 or newer. See the [web reference](https://e2e.com/docs/reference/web).
