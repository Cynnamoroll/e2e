---
'@e2e-dev/mobile-experimental': patch
---

Fix a locator matching the buttons of a system alert that a tap just answered on an iOS simulator. A tap on a system alert returns once the alert is gone and the app is in front again, as `context.alert()` does.
