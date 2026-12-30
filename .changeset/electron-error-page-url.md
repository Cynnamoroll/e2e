---
'@e2e-dev/electron': patch
---

Fix `screen.url()`, `toHaveURL`, and `waitForURL` on Electron reading the address of a page that failed to load. A window on the error page now reads `chrome-error://chromewebdata/`, as on Chromium.
