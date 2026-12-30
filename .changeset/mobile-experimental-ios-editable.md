---
'@e2e-dev/mobile-experimental': patch
---

Fix `toBeEditable()` on iOS: a native text field now passes, a disabled one reads as disabled, and a text view that cannot be edited reads as read-only. Every iOS field failed with `no read-only state`.
