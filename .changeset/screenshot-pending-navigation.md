---
'@e2e-dev/web': patch
'@e2e-dev/electron': patch
---

Fix `screen.screenshot()` and the failure screenshot timing out on Chromium and Electron while a navigation waits for its response. They now capture the page still showing.
