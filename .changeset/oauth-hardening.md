---
'e2e': patch
---

Fix `e2e login` and token refresh to reject redirects of token requests, strip terminal escapes from provider messages, and keep a refreshed token in memory when it cannot be saved. `opencodeConsole()` accepts only `https://opencode.ai`.
