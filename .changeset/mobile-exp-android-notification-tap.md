---
'@e2e-dev/mobile-experimental': patch
---

Fix a tap on an Android notification that just came in doing nothing. Android drops touches on a notification for its first 700 ms, so the tap waits for that.
