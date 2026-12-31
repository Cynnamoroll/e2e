---
'@e2e-dev/mobile-experimental': patch
---

Fix `scrollUntilVisible()` on an iPhone or iPad scrolling past its target. The list coasted on after each step and moved further than its own height, so a row could go by between two reads. A swipe of 800 ms or longer now slows to a stop, as on a simulator, and the list rests where it was dragged.
