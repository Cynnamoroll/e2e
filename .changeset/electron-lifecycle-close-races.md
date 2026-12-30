---
'@e2e-dev/electron': patch
---

Fix opening and closing Electron apps:

- `app.open()` waits until the first window is ready for input, and fails with `APP_NOT_OPEN` when no page can load.
- It starts the app again after the app quit by itself.
- An app that opens a dialog at startup, relaunches itself, or ignores quit no longer hangs the test or stays running.
- `APP_NOT_OPEN` quotes the error the main script threw.
- `app.open({ restart: true })` keeps the cookies and storage the app just saved.
