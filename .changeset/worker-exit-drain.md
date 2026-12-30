---
'e2e': patch
---

Fix workers cutting off async exit hooks at the end of a run, which printed `SYNCHRONOUS TERMINATION NOTICE` when the config imports a package that uses `exit-hook`, such as `embedded-postgres`.
