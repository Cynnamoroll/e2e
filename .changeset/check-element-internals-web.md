---
'@e2e-dev/dom': patch
'@e2e-dev/web': patch
---

Fix `check()` and `uncheck()` on `web()` misreading a custom element that holds its checked state through `ElementInternals`: with no `role` attribute it failed as "Not a checkbox or radio button", and with a `role` attribute but no `aria-checked` it read as unchecked, so `uncheck()` passed without clicking. Such an element's state now comes from Chromium's accessibility tree, as on `electron()`.
