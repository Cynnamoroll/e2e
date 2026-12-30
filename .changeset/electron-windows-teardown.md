---
'@e2e-dev/electron': patch
---

Fix `EPERM` errors on Windows when the test's app data is deleted, and `app.open()` failing with a relative `TMPDIR`.
