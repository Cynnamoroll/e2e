---
'@e2e-dev/mobile': patch
---

Fix the error for an app that is not installed, which now fails with `TEST_SETUP_FAILED` and says how to install it. `e2e doctor` checks that an iOS `app.appPath` is a simulator build.
