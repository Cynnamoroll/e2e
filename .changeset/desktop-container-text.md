---
'@e2e-dev/desktop': patch
---

Fix `toHaveText()`, `toContainText()`, and `textContent()` on a desktop table, list, group, pane, or window, which read only its name, and on a row or cell, which left out the values of its text fields. They now read the text shown inside it, so `not.toContainText()` no longer passes while a row shows the text.
