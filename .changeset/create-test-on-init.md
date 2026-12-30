---
'e2e': patch
---

Add `createTest(config)`, which types `test` with the targets and services of `e2e.config.ts`. `e2e init` now writes this file:

```ts
// tests/e2e-fixtures.ts
import { createTest } from 'e2e';
import config from '../e2e.config.js';

export const test = createTest(config);
```

Imports of `test` from `e2e` or an engine package still work. See [`createTest`](https://e2e.com/docs/reference/test#createtest).
