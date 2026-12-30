---
'@e2e-dev/mobile-experimental': patch
---

Fix `app.open()` hanging until the test timed out on Android when another app took the front back right after it, as Settings does when a link has just opened one of its pages. The app is brought forward again after two seconds.
