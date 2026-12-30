---
'@e2e-dev/mobile-experimental': patch
---

Fix `screen.back()` doing nothing on iOS when it runs right after an alert was answered or while a screen is still coming in. It now waits for the back button to take a tap, as `tap()` does.
