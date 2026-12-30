---
'@e2e-dev/web': patch
---

Fix `postData` missing on Chromium from `waitForRequest`, `waitForResponse`, and `context.trackRequests` when the page sends a `Blob` body, for example with `navigator.sendBeacon()`, and no route intercepts the request.
