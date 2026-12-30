---
'@e2e-dev/mobile-experimental': patch
---

Fix React Native `testID`s, roles, headings, hints, and checked or selected state missing on `apksim:` devices, and rows scrolled out of a list counting as visible.

The engine now reads an app it opens there the way it does on a device. A screen with a WebView crashes the app on apksim since this change, because apksim has no WebView for an app started this way.
