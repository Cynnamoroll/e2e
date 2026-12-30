---
'@e2e-dev/mobile': patch
---

Fix taps and other actions on devices that ran too early:

- They wait while a screen, drawer, or keyboard slides over the element.
- `app.open()` waits until the app can be read, and restarts an Android app that is stuck on its crash dialog.
- iOS controls partly under the keyboard count as visible, and a tap waits until the keyboard is out of the way.
