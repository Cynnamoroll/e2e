---
'@e2e-dev/mobile-experimental': patch
---

Fix `tap()` and the other touch actions on an iPhone or iPad missing the items of the system share sheet. Their frames were read from the corner of the sheet, so a tap on Copy landed above the sheet and dismissed it. The items now read where they show.
