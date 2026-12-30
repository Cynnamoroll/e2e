---
'@e2e-dev/mobile-experimental': patch
---

Fix a tap or a swipe that an iOS system alert blocks failing without a word about the alert. The failure has the alert's title and says to answer it with `context.alert('dismiss')` or `context.alert('accept')`.
