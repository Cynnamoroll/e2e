---
'@e2e-dev/mobile-experimental': patch
---

Fix Android sessions failing with `the automation server did not start`, and `app.open()` failing with `has no screen a launcher can open`, while the device is still starting. A session now waits up to 30 seconds for Android to start, so a system restart in the middle of a run no longer fails every test that follows.
