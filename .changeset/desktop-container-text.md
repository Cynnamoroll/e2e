---
'@e2e-dev/desktop': patch
---

Fix text and state reads on desktop:

- `toHaveText()` on a table, list, row, or window reads the text inside it, not only its name.
- Very long macOS lists no longer fail with `LOCATOR_NOT_FOUND`.
- `not.toBeVisible()` fails when the window cannot be read, instead of passing.
- `press()` fails when the shortcut's menu item is disabled.
- `fill()` accepts decimal values on sliders.
