---
'@e2e-dev/electron': patch
---

Fix `getByText()` on `electron()` matching an svg icon by its `<title>` as visible text. The match is now the hidden `<title>`, as on `web()`, so `toBeVisible()` fails and `tap()` no longer clicks the icon. `getByText(text, { visible: true })` now matches nothing when the innermost match is hidden, as on `web()`.
