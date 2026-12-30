---
'e2e': patch
'@e2e-dev/html-reporter': patch
---

Add a warning to terminal, markdown, and HTML reports when the machine was short of CPU or memory during the run. `report.json` has the numbers in `run.systemLoad`.
