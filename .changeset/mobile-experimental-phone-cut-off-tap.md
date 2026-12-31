---
'@e2e-dev/mobile-experimental': patch
---

Fix `tap()` and the other touch actions on an iPhone or iPad refusing a node that the edge of the screen or of its list cuts off, with "something covers the element". The touch now lands on the part of the node that shows, when that part is at least 8 points wide and 8 points tall. A thinner sliver still reads as visible, and a touch on it is refused as off screen or as covered, with nothing sent.
