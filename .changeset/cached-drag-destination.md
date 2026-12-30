---
'e2e': patch
'@e2e-dev/core': patch
---

Fix cached `agent.act` steps acting on the wrong control when a same-named control has another test ID, covers the recorded point, or appears before the real one renders. Recordings also keep browsers, viewports, locales, and time zones apart.
