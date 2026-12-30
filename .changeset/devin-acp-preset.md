---
'@e2e-dev/acp': patch
'@e2e-dev/core': patch
---

Add the `devin()` and `antigravity()` presets to run agent steps on Devin CLI and Antigravity CLI.

```ts
import { antigravity, devin } from '@e2e-dev/acp';

agents: {
  devin: { executor: devin({ model: 'swe' }) },
  agy: { executor: antigravity() },
}
```

`WINDSURF_API_KEY` and `GEMINI_API_KEY` are redacted. See [Use your coding agent](https://e2e.com/docs/subscriptions#use-your-coding-agent).
