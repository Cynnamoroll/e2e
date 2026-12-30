---
'@e2e-dev/mobile': patch
---

Add saved sessions on local iOS simulators and Android devices, so a test can start signed in. A hosted device provider can support them with `storage`.

`context.storage.clear()` on an iOS simulator now also clears App Groups, recent `UserDefaults` writes, and permissions. See [Hosted devices](https://e2e.com/docs/mobile#hosted-devices).
