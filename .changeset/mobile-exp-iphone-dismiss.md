---
'@e2e-dev/mobile-experimental': patch
---

Fix `screen.keyboard.dismiss()` on a physical iPhone or iPad failing in React Native apps with "this screen has no way to hide the keyboard", and returning before a keyboard that was still on its way up.
