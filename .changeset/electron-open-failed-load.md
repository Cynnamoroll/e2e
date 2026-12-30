---
'@e2e-dev/electron': patch
---

Fix `app.open()` on Electron passing when the app's window could not load its page. Unless another window loads a page, it now fails with `APP_NOT_OPEN` at the open timeout and names the address.
