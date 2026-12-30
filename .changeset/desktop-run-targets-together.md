---
'@e2e-dev/desktop': patch
---

Fix runs with two or more `desktop()` targets failing before the first test, and an app that quits early leaving its helper processes running.
