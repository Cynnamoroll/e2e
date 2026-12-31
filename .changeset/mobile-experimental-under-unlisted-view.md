---
'@e2e-dev/mobile-experimental': patch
---

Fix `tap()` on an iOS simulator pressing a view that accessibility does not list when it lies over the node, such as a bar that SwiftUI pins over the bottom of a list. The tap is now refused as covered, except in landscape and on the home screen.
