---
'e2e': minor
'@e2e-dev/core': minor
---

**Breaking:** Fail with `INVALID_CONFIG` when one process loads two different versions of `@e2e-dev/core`, from 0.27.0 on.

#### Migration

Keep `e2e` and `@e2e-dev/core` on the same version, and run the project's own binary:

```diff
- "@e2e-dev/core": "^0.26.1",
+ "@e2e-dev/core": "^0.27.0",
  "e2e": "^0.27.0"
```
