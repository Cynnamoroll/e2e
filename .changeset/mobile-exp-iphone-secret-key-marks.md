---
'@e2e-dev/mobile-experimental': patch
---

Fix a video with `videoTouches` on a physical iPhone marking every key of a `sensitive` fill, so that the marks spelled the secret. The keys of such a text are now tapped without a mark, and are left to the runner where Xcode can only tap in a way that the test log records.
