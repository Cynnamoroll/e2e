---
'@e2e-dev/acp': patch
---

Fix `antigravity()` failing steps with `POLICY_DENIED` when Antigravity reads back a screenshot or resource offloaded by a step tool.

Reads remain limited to exact offloaded resource files from completed step tools in the same session, and all other file reads are still denied.
