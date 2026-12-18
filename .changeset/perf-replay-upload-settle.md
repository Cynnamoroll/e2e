---
'e2e': patch
'@e2e-dev/core': patch
---

Fix slow `agent.act()` cached replay after focused-field caret and selection keys by skipping redundant post-key settle waits.
