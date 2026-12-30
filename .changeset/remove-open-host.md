---
'e2e': minor
---

**Breaking:** Remove `openHost` and its types (`E2EHost`, `E2ESession`, `OpenHostOptions`, `OpenSessionOptions`, `StepRecord`) from `e2e/runner`.

#### Migration

```diff
- import { openHost } from 'e2e/runner';
+ import { launch } from '@e2e-dev/core';
```

Call `launch(engine, { agents: { default: { model } } })`, then use `context.screen` and `context.agent`. See [@e2e-dev/core](https://e2e.com/docs/core).
