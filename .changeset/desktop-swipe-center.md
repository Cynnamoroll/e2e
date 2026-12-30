---
'@e2e-dev/desktop': patch
---

Fix `screen.swipe()` and `screen.scrollUntilVisible()` on desktop scrolling the first scrollable pane in the window, such as a sidebar. They now scroll the innermost pane under the window's center, as the docs say.
