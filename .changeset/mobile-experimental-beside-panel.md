---
'@e2e-dev/mobile-experimental': patch
---

Fix `tap()` on an iOS simulator landing on a scrolling panel that lies over the middle of a node, such as an open drawer over its dimmed backdrop. The tap now goes to the part of the node beside the panel.
