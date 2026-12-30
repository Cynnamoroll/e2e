---
'@e2e-dev/mobile-experimental': patch
---

Fix taps on an iOS simulator taking up to 3 seconds each while a UIKit animation that repeats is running, and up to 400 ms longer each beside any other animation that never ends.
