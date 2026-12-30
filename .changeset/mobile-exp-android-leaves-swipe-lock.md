---
'@e2e-dev/mobile-experimental': patch
---

Change `app.open()` and `screen.navigate()` on Android to leave a lock screen that takes only a swipe and to turn on a display that is off, instead of failing with `the Android screen is locked`. A lock that asks for a PIN, pattern, or password still fails that way.
