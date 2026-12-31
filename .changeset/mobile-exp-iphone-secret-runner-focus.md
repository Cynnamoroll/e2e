---
'@e2e-dev/mobile-experimental': patch
---

Fix a `sensitive` fill on a physical iPhone typing the rest of its text into the next field when the app handed the focus on at a key that the runner typed. The runner now types such a text one character at a time and looks where the focus is before each, and the fill fails once another field has it.
