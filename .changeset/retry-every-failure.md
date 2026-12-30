---
'e2e': patch
'@e2e-dev/core': patch
---

Retry tests that failed because of the engine, device, app, or model provider under `retries`, not only failed assertions. A missing model key now fails with `MODEL_UNAVAILABLE` (exit code 2) and is not retried.
