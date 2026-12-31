---
'@e2e-dev/electron': patch
---

Fix `screen.tapAt()`, `screen.doubleTapAt()`, and an agent's point actions on `electron()` missing a cross-origin iframe right after `screen.reload()` or a navigation while the step passed.
