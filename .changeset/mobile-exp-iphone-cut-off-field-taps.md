---
'@e2e-dev/mobile-experimental': patch
---

Fix `fill()` on a physical iPhone tapping beside a scroller to select the old text of a field that the scroller cuts off. The four taps went to the middle of the field, which was on whatever is next to the scroller. They now go to the part of the field that shows.
