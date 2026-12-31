---
'@e2e-dev/mobile-experimental': patch
---

Fix `tap()` and the other touch actions on an iOS simulator pressing what lies on top of a covered node, such as a sheet or a modal backdrop over a button, and missing a node that its parent cuts off. A covered node is now refused as covered, and a cut-off node takes the touch on the part that shows. In landscape and on the home screen, a covered node still takes the tap.
