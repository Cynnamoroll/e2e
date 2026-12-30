---
'e2e': patch
'@e2e-dev/core': patch
---

Add a hint to the `LOCATOR_NOT_FOUND` error from `dragTo()` when a role query looks for a drop target that stays hidden until the source is pressed. The hint says to locate that target with `getByTestId()` or `screen.locator()`.
