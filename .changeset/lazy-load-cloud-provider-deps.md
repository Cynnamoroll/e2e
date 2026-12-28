---
'@e2e-dev/notte': patch
'@e2e-dev/e2b': patch
'@e2e-dev/limrun': patch
---

Reduce config and CLI startup time when importing `notte()`, `e2b()`, and `limrun()` by deferring runtime dependencies until a run uses them.
