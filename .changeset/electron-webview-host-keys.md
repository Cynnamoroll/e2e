---
'@e2e-dev/electron': patch
---

Fix `screen.keyboard.type()`, `screen.keyboard.press()`, and agent typing on a window whose focused element is a `<webview>`, for example after `screen.tapAt()` into the guest. The keys now reach the guest, where before they went to the host page while the call passed.
