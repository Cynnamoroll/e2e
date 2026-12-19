---
'e2e': patch
---

Speed up `e2e doctor` by deferring OAuth and model SDK imports until needed and running independent checks in parallel.
