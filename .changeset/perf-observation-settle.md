---
'e2e': patch
'@e2e-dev/core': patch
'@e2e-dev/electron': patch
---

Skip redundant `agent.act()` settle waits when viewport intersection confirms a scrolled target is already fully in view and when replaying caret-only keyboard presses with fresh focus.
