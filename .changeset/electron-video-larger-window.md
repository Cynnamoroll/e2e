---
'@e2e-dev/electron': patch
---

Fix Electron videos and screenshots:

- Videos no longer lose their end after a still period, or shrink a window that is much larger than the first one.
- Screenshots of a zoomed window show the whole window.
- Screenshots draw a paused animation at its end and hide the text caret inside shadow roots.
