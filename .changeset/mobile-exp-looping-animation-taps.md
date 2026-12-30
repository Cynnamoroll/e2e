---
'@e2e-dev/mobile-experimental': patch
---

Fix actions on a control that stays in place waiting out the whole `transition` every time while something else on the screen moves in a loop. The first action after the loop starts still waits once, and the next ones go out right away.
