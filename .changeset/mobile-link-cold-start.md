---
'@e2e-dev/mobile': patch
---

Fix opening a link in a closed app: the link itself now starts the app, so the screens behind it exist and `screen.back()` works. Targets with `app.launchArguments`, and web links on an iOS simulator, still start the app first.
