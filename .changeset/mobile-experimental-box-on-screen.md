---
'@e2e-dev/mobile-experimental': patch
---

Fix `boundingBox()` on iOS reporting the whole frame of a node that the edge of the screen cuts off. It now reports the part that is on the screen, as on Android.
