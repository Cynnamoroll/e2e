---
'@e2e-dev/mobile': patch
---

Fix SwiftUI menus, which are now found with `getByRole('button')` and open inside lists, and `screen.keyboard.dismiss()` on SwiftUI forms. On iOS 26, some menus still refuse the tap, which now fails with `ACTION_FAILED`.
