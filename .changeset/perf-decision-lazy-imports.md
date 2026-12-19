---
'@e2e-dev/decision': patch
---

Defer loading `ai`, `zod`, and `@swc/anyfiles-image` until decision functions run, speeding up CLI commands and config loading.
