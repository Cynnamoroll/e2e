---
'@e2e-dev/dom': patch
'@e2e-dev/web': patch
---

Fix `fill()` leaving an `<input type="number">` empty on Firefox when the value has spaces around it, such as `' 42 '`. The spaces are now trimmed before typing, as on Chromium and WebKit.
