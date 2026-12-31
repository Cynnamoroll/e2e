---
'@e2e-dev/mobile-experimental': patch
---

Fix `fill()` on an iOS simulator typing into another text field that lies over the one it was called on. Where two fields overlap, the text goes to the field that the locator found, and the fill fails when a tap does not give that field the focus.
