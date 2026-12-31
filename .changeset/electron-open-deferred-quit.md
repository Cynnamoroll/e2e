---
'@e2e-dev/electron': patch
---

Fix `app.open()` on Electron returning at once while an app that put off its quit, for example to clean up first, is still quitting. It now waits for the app to exit and launches it again.
