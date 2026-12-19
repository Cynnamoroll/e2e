---
'@e2e-dev/github': patch
---

Defer loading `e2e` inside the GitHub reporter until `onRunFinished` renders in GitHub Actions, speeding up config loading and local CLI commands.
