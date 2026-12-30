---
'@e2e-dev/mobile-experimental': patch
---

Fix `tap()` on the button of a SwiftUI `Menu` in a list row on an iPhone with iOS 27. The tap went to the middle of the row and was reported done while no menu opened.
