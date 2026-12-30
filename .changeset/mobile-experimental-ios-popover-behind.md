---
'@e2e-dev/mobile-experimental': patch
---

Fix locators on iOS finding nothing of the screen behind an open popover, such as the calendar of a compact date picker. `expect(locator).toHaveText()` on a text beside the popover now reads it, and a tap on such a node still fails until the popover closes.
