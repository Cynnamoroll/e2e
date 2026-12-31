---
'@e2e-dev/web': patch
---

Report a Chromium that closes gracefully between steps, such as after `Browser.close` from a provider or a `SIGTERM`, as `ENGINE_FAILURE` instead of `APP_NOT_OPEN`, as a killed browser is. `context.screens()` and `context.waitForScreen()` now also fail at once with `ENGINE_FAILURE` when the browser is lost, instead of seeing no screens until the wait times out.
