---
'e2e': patch
'@e2e-dev/core': patch
'@e2e-dev/web': patch
---

Reduce unnecessary `agent.act()` waits after caret-only keyboard replay and scrolling to controls already in view.
