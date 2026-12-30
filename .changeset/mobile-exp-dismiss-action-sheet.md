---
'@e2e-dev/mobile-experimental': patch
---

Fix `context.alert('dismiss')` failing with `ACTION_FAILED` on iOS while a confirmation dialog or an action sheet is up. A sheet that shows no cancel button is dismissed with a tap beside it, so none of its actions runs. A sheet with no cancel button and no room beside it is not dismissed: the call fails with `ACTION_FAILED` and says so. It fails too when another alert or a permission prompt takes the place of the sheet before it is dismissed, and leaves that one alone.
