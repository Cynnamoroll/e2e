---
'@e2e-dev/mobile-experimental': patch
---

Fix `screen.startRecording()` failing with `UNSUPPORTED_CAPABILITY` on a physical iPhone or iPad. The recording is an MP4 of the device's screen, and `video` in the config now records there too.
