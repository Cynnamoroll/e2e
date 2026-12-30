---
'e2e': patch
---

Fix Ctrl-C skipping `afterEach` hooks and the report when the config or a package it imports, such as `embedded-postgres`, adds a signal listener that exits the process. On Node.js, those listeners now run after the teardown.
