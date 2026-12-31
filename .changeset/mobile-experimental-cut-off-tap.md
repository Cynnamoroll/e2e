---
'@e2e-dev/mobile-experimental': patch
---

Fix `tap()` and the other touch actions on an iOS simulator refusing a node that the edge of the screen or of its list cuts off, with "is off screen" or "is covered where a tap would land".

The touch now lands on the part of the node that shows, when that part is at least 8 points wide and 8 points tall. A thinner sliver still reads as visible, and a touch on it is refused as before, with nothing sent.
