---
'@e2e-dev/mobile-experimental': patch
---

Fix `fill()` on an iOS simulator failing with "the field kept the text it had" for a text of one character that is the field's placeholder, such as `0` in a quantity field whose placeholder is `0`.
