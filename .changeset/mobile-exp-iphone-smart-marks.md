---
'@e2e-dev/mobile-experimental': patch
---

Fix `fill()` on a physical iPhone passing with typographic quotes or a full stop in the field. iOS rewrites a straight quote and a double space when the keys on the screen type them, so a text such as `5'2"` or `3  4` is now compared with the field and typed once more by the runner when iOS changed it.
