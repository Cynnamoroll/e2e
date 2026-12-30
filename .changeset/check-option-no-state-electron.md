---
'@e2e-dev/electron': patch
---

Fix `check()` and `uncheck()` on `electron()` failing with "no checked state" on an ARIA `option` or `treeitem` that has no `aria-checked` yet. It now reads as unchecked and is clicked, as on `web()` and in `isChecked()`.
