---
'@e2e-dev/mobile-experimental': patch
---

Fix `tap()` and the other touch actions on an iPhone or iPad pressing what lies on top of a covered node, such as a sheet, a modal backdrop or the panel of an open drawer, and missing a node that its parent cuts off. As on a simulator, a covered node is now refused as covered, a cut-off node takes the touch on the part that shows, and a node that a view cuts off whole reads as hidden. In landscape and on the home screen, a covered node still takes the tap and a node that is cut off whole still reads as visible.
