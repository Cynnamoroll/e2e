---
'@e2e-dev/dom': patch
'@e2e-dev/web': patch
---

Fix `check()` and `uncheck()` on `web()` succeeding when they close their own popup tab although the box ended in the wanted state only through the app's own scripted click, or a `change` listener the app added during the click set the box back. These now fail with `ACTION_FAILED`, as on `electron()`.
