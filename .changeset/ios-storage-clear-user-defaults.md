---
"@e2e-dev/mobile": patch
---

On a local iOS simulator, `context.storage.clear()` now also clears a `UserDefaults` value the app wrote just before the call. An app that had just signed in could still be signed in at the next `app.open()`.
