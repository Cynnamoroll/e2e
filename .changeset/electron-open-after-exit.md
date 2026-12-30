---
'@e2e-dev/electron': patch
---

Fix `app.open()` doing nothing right after an Electron app ends with `app.exit()` or `process.exit()`. It now launches the app again.
