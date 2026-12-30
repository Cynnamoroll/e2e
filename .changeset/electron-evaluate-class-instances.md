---
'@e2e-dev/electron': patch
---

Fix `app.evaluate` and `screen.evaluate` returning `{}` for a class instance. A value with `toJSON()`, such as a `DOMRect` or a `URL`, now comes back as what `toJSON()` returns, and a `Map`, `Set`, `Error`, or class instance with no fields, such as a DOM element, fails with `INVALID_ARGUMENT`. A `Buffer` result now comes back as `{ type: 'Buffer', data: [...] }`.
