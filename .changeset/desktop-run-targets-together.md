---
'@e2e-dev/desktop': patch
---

Fix a run with two or more `desktop()` targets failing before any test with `UNSUPPORTED_CAPABILITY` ("already reserved by engine desktop"). Desktop targets now run at the same time, as documented.
