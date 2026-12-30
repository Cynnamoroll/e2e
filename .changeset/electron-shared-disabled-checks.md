---
'@e2e-dev/electron': patch
---

Fix Electron actions to check disabled and inert controls as the web engine does. Tapping a disabled form-associated custom element, or the label of a disabled control, now fails, and `aria-disabled` on an ancestor no longer blocks an element without a widget role.
