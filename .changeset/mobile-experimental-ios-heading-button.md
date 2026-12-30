---
'@e2e-dev/mobile-experimental': patch
---

Fix `getByRole('button')` on iOS not finding a button that iOS also marks as a heading, such as the header of a SwiftUI `DisclosureGroup`. It read as a `heading`.
