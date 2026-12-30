---
'@e2e-dev/mobile': patch
---

Fix text input on devices:

- `fill()` works on prefilled iOS fields and on fields that format the text while you type.
- `fill()` refuses a line break in a single-line iOS field, instead of submitting the form.
- `press()` on a disabled field fails instead of typing into another one.
- `press('Enter')` on iOS no longer hangs while a page loads.
