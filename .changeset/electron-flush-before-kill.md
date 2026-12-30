---
'@e2e-dev/electron': patch
---

Fix `app.close()` and `app.open({ restart: true })` losing the cookies and storage an Electron app had just saved when the app refuses to quit, for example a window that hides instead of closing. A packaged app built with the `EnableNodeCliInspectArguments` fuse off can still lose them.
