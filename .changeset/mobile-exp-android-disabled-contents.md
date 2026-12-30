---
'@e2e-dev/mobile-experimental': patch
---

Fix the text of a disabled Android control reading as enabled. The title of a disabled menu action, and any text inside a disabled button or row, now passes `toBeDisabled()`.
