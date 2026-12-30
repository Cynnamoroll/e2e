---
'e2e': patch
'@e2e-dev/core': patch
'@e2e-dev/acp': patch
---

Change cached `agent.act` steps to run read-only project tools again during replay instead of skipping them. When a tool returns something else, the step goes back to the agent, or fails with `REPLAY_MISSING` under `--strict-cache`.
