---
'@e2e-dev/mobile-experimental': patch
---

Fix `fill()` on a physical iPhone failing with "the field kept the text it had" and leaving a mix of the old and the new text in a field that its keyboard covers. When the focusing tap puts the caret inside the old text, `fill()` now selects what the backspaces left while the keyboard is away. Where it still cannot, the failure says to scroll the field out from under its keyboard first.
