---
'@e2e-dev/electron': patch
---

Fix `screen` reading the app's new window when the app opens it and closes the first window at once. `screen` calls now fail with `ACTION_FAILED`, as they do when the first window closes later.
