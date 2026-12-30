---
'@e2e-dev/electron': patch
---

Fix clicks and key presses failing when they close their own window. Input and screenshots on a crashed window now fail with `APP_NOT_OPEN` instead of passing or timing out.
