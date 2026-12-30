---
'@e2e-dev/mobile-experimental': patch
---

Fix times shifted by the time zone of your machine in Android's date and time dialogs on `apksim:` devices. The app now runs in UTC there, which is the only zone apksim gives its Java side.
