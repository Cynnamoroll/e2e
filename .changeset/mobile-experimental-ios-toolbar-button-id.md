---
'@e2e-dev/mobile-experimental': patch
---

Fix `getByTestId()` on iOS 26 failing with `LOCATOR_AMBIGUOUS` for a button of a SwiftUI toolbar, on a simulator and by the same rule on an iPhone. iOS lists the view around the button under the same identifier and label, and only the button keeps them now.
