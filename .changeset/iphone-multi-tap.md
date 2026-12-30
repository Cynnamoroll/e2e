---
'@e2e-dev/mobile-experimental': patch
---

Fix `doubleTap()`, `dblclick()`, and `tap({ count })` landing one tap too few on a physical iPhone or iPad. Every tap now lands, about 120 ms after the one before, so a double tap recognizer that waits 200 ms for the second tap counts it. A count that can take longer than the call's timeout fails before the first tap and says how long, so raise `timeout` for it.
