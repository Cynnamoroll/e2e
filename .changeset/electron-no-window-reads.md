---
'@e2e-dev/electron': patch
---

Fix `not.toBeVisible()`, `toBeHidden()`, and `toHaveCount(0)` passing when an Electron app has no open window. They now fail with `APP_NOT_OPEN`.
