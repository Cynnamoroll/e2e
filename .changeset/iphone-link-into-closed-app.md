---
'@e2e-dev/mobile-experimental': patch
---

Fix `screen.navigate()` into a closed app on a physical iPhone or iPad. The app now starts with the link, so it reports the link as its initial URL instead of getting it after it started.
