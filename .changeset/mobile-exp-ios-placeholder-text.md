---
'@e2e-dev/mobile-experimental': patch
---

Fix `fill()` on an iOS simulator failing when the app formats the text into the words of the field's placeholder.

`toHaveValue()` reads that text right after the fill.
