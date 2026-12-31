---
'@e2e-dev/mobile-experimental': patch
---

Fix `isVisible()` and `toBeHidden()` on an iOS simulator reading a node as visible when a view around it cuts it off whole, such as a box below the bottom edge of a frame that clips what is in it. Such a node now reads as hidden, except in landscape and on the home screen.
