---
'@e2e-dev/mobile-experimental': patch
---

Fix `tap()` on Android pressing a view that lies over the node and takes no click itself, such as a bottom sheet that rests over a row, and landing on the panel of an open drawer when aimed at its dimmed backdrop. The covered node is now refused as covered, and the tap on the backdrop goes beside the panel.
