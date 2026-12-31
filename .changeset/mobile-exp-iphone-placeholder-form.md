---
'@e2e-dev/mobile-experimental': patch
---

Fix `fill()` on a physical iPhone emptying a field and typing its text a second time when the app shows the text as the words of the field's placeholder, such as `john smith` in a field that formats it into its placeholder `John Smith`. The fill passed, and took a few seconds longer.
