---
'@e2e-dev/electron': patch
---

Fix `screen.mouse` ignoring arguments it does not support. `move(x, y, { steps })` moved in one step and `down({ clickCount: 2 })` sent a single press. These calls now fail with `INVALID_ARGUMENT`, as do `down` and `up` options other than `button`.
