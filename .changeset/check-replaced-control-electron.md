---
'@e2e-dev/dom': patch
'@e2e-dev/electron': patch
---

Fix `check()` and `uncheck()` on `electron()` passing when the click replaced an ARIA checkbox, radio, or switch with a copy in the wrong state. They now read the control their locator finds after the click and fail with `ACTION_FAILED` if it stays in the wrong state, as on `web()`. A control the click removed from the page still counts as done.
