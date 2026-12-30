---
'@e2e-dev/electron': patch
---

Fix `pressSequentially()` typing at the start of a prefilled text field, textarea, or contenteditable element in Electron. As on the web, `focus()` and `pressSequentially()` now put the caret at the end of a field that did not have focus, and `press()` sends its key at the start of a text input that did not have focus.
