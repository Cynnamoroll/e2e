---
'@e2e-dev/smol': patch
---

Fix `smol()` leaving a machine running after a cancelled start, and failing a lease because another client was cancelled.
