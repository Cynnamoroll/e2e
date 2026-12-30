---
'@e2e-dev/electron': patch
---

Fix `screen.evaluate()` and `app.evaluate()` returning `{}` for a class instance. A value with `toJSON()` returns its result, and a `Map`, `Set`, `Error`, or DOM element fails with `INVALID_ARGUMENT`. Errors keep their full message.
