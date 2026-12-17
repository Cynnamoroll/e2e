---
'@e2e-dev/core': patch
---

Fix slow `agent.act()` cached replay when an upload immediately follows a tap on the exact same file-input target.
