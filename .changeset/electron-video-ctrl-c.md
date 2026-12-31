---
'@e2e-dev/electron': patch
---

Fix a terminal Ctrl+C ending a video recording early. The video now runs until `screen.stopRecording()` or the test's teardown stops it, instead of ending at the Ctrl+C or failing with `the video ... could not be finalized`.
