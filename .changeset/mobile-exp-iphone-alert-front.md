---
'@e2e-dev/mobile-experimental': patch
---

Fix locators finding nothing visible of the app for a moment after a system alert was answered on a physical iPhone. A tap on a system alert and `context.alert()` return once the app is in front again.
