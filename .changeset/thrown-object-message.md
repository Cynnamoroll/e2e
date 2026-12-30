---
'e2e': patch
'@e2e-dev/core': patch
---

Fix a thrown or rejected object that isn't an `Error` showing as `[object Object]` in failures instead of what it holds, such as `{ code: '23505', message: 'duplicate key value' }`.
