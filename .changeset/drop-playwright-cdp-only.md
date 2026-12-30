---
'@e2e-dev/web': minor
---

**Breaking:** Drive Chromium, Firefox, and WebKit directly over CDP, and remove the `playwright-core` dependency.

Chromium is a pinned Chrome for Testing build. Firefox and WebKit are pinned standalone builds from `downloads.e2e.com`, checked with SHA-256.

#### Migration

Update the browser cache in CI:

```diff
- path: ~/.cache/ms-playwright
+ path: ~/.cache/e2e/browsers
```

- Set `E2E_BROWSERS_PATH` instead of `PLAYWRIGHT_BROWSERS_PATH`, and `E2E_DOWNLOAD_HOST` instead of `PLAYWRIGHT_DOWNLOAD_HOST`. To download through a proxy, set `NODE_USE_ENV_PROXY=1` with `HTTPS_PROXY`.
- Firefox and WebKit run headless on macOS arm64, Linux x64 and arm64, and Windows x64. `--headed`, other hosts, and `file:` app URLs fail with `UNSUPPORTED_CAPABILITY`. Use Chromium there.
- On Linux, Firefox needs glibc 2.39 or newer (Ubuntu 24.04), and WebKit needs a non-root user and unprivileged user namespaces.
- `webMcp` works only in Chromium. WebKit no longer supports `timezoneId`. Firefox no longer accepts the `local-network-access`, `push`, and `screen-wake-lock` permissions.
- `surfaceOf()` takes a context instead of an engine and returns CDP sessions instead of Playwright objects:

```diff
- const title = await surfaceOf(engine)!.page().title();
+ const session = surfaceOf(context)!.page();
+ const { result } = await session.send<{ result: { value: string } }>('Runtime.evaluate', { expression: 'document.title' });
```

- A Chromium locator with more than 50,000 candidate elements fails with `ENGINE_FAILURE`. Narrow it with `.first()`, `{ within }`, or a more specific selector.
- A cookie set with a `url` now defaults to the RFC 6265 path: `https://example.com/api/login` gives `/api`, not `/api/`. Pass `domain` and `path` to choose another.

See [Installing browsers](https://e2e.com/docs/reference/web#installing-browsers) and [surfaceOf](https://e2e.com/docs/reference/web#surfaceof).
