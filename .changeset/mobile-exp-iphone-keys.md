---
'@e2e-dev/mobile-experimental': patch
---

Fix typing on a physical iPhone or iPad closing the app's keyboard for a moment and losing characters, as in the boxes of a one-time code. A text of up to 20 taps is typed with the keys of the on-screen keyboard, about 0.28 s for each tap, and `fill()` selects old text of more than four characters to erase it with one key. A longer text, and one with a letter where iOS would correct it, is typed as before.
