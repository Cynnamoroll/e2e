---
'@e2e-dev/mobile-experimental': patch
---

Fix an app crash on an `apksim:` device being reported only as no app running in the instance. The error now says that the app crashed, with the signal or exception and the path of apksim's crash report.
