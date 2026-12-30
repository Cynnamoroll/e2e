---
'@e2e-dev/dom': patch
'@e2e-dev/electron': patch
---

Fix `setInputFiles()` on a folder input in Electron returning before the input holds the folder's files, so a submit right after it sent no files.
