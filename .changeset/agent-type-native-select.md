---
'e2e': patch
'@e2e-dev/core': patch
'@e2e-dev/dom': patch
'@e2e-dev/web': patch
---

Fix the agent's `type` tool reporting that it typed into a native `<select>` while the value stayed the same and the Chromium popup stayed open. When `type` replaces the value of a `<select>`, as it does by default, it now fails and tells the agent to pick an option with `select`. The `fill()` error on a `<select>` gives the same hint.
