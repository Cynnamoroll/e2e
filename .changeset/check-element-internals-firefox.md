---
'@e2e-dev/dom': patch
'@e2e-dev/web': patch
---

Fix `uncheck()` passing without a click on Firefox and WebKit when a `role="checkbox"` element keeps its checked state only in `ElementInternals`, and `check()` failing on it once it was checked.
