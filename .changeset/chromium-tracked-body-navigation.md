---
'@e2e-dev/web': patch
---

Fix `context.trackRequests` and `waitForResponse` on Chromium failing to read a response body when the page navigates right after its fetch finishes.
