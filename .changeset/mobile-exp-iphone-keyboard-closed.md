---
'@e2e-dev/mobile-experimental': patch
---

Fix typing on a physical iPhone or iPad going on after the app closed the keyboard partway through a text. `fill()` and `screen.keyboard.type()` now fail and say how many characters were typed, which they leave out for a `sensitive` text.
