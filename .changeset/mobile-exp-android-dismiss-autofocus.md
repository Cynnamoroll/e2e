---
'@e2e-dev/mobile-experimental': patch
---

Fix `screen.keyboard.dismiss()` on Android returning before the keyboard of a field that takes the focus by itself came up.

The keyboard then opened after the call and took the next `screen.back()`.
