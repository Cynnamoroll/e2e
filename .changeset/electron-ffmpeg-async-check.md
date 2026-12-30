---
'@e2e-dev/electron': patch
---

Fix the first video recording blocking the test process for up to 10 seconds while it checks the `ffmpeg` on `PATH`. Cancelling the recording start now also stops the check.
