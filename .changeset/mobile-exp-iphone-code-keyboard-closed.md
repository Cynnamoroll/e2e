---
'@e2e-dev/mobile-experimental': patch
---

Fix `screen.keyboard.type()` of a short code on a physical iPhone going on with the runner's keys after the app closed the keyboard on one of its characters. The call now fails there and says how many characters were typed, as it does for any other text.
