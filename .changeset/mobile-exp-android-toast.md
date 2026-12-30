---
'@e2e-dev/mobile-experimental': patch
---

Fix an Android toast missing from the snapshot. Its message is now on the screen for as long as the toast shows, so `getByText` finds it and `toBeVisible()` passes. A toast takes no touches, so a tap on its message is refused as covered.
