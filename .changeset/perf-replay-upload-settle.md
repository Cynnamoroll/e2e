---
'e2e': patch
'@e2e-dev/core': patch
'@e2e-dev/dom': patch
---

Fix slow `agent.act()` cached replay when an upload immediately follows a tap on the exact same file-input target.
