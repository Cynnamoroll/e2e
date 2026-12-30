---
'@e2e-dev/web': patch
'@e2e-dev/electron': patch
---

Fix `toHaveScreenshot` capturing another part of a right-to-left or `vertical-rl` page that overflows to the left on a dense display, which left its masks over empty space. Chromium and Electron now capture the part the viewport shows.
