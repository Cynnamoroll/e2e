---
'@e2e-dev/mobile-experimental': patch
---

Fix a sideways `swipe()` on a pager starting on a carousel, or another sideways scroller, that covers its centre.

On an element that scrolls sideways itself, the swipe now starts on the largest part that no such scroller covers, so it turns a pager with a carousel inside. On any other element it starts at the centre, as before.
