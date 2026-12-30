---
'e2e': patch
'@e2e-dev/core': patch
'@e2e-dev/web': patch
---

Speed up `e2e` commands, worker startup, test collection, and locators and `agent.act()` on large pages. Workers use less memory, and runs on Node 22 no longer get slower with every test.
