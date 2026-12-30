---
"@e2e-dev/electron": patch
---

Fix mouse `swipe()` and `scrollUntilVisible()` on Electron scrolling the wrong distance or the wrong element. `screen.swipe()` now scrolls by a share of the scroll container under the pointer, not of the window, and `locator.swipe()` aims past a nested scrollable pane that covers the element's centre, as on web.
