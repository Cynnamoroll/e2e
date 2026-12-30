---
'@e2e-dev/mobile-experimental': patch
---

Fix `context.foregroundApp()` naming the app that `app.close()` had just ended on a physical iPhone or iPad. It now fails with `APP_NOT_OPEN`, as it does on a simulator.
