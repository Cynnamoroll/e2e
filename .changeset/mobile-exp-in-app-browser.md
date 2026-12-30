---
'@e2e-dev/mobile-experimental': patch
---

Fix locators finding nothing of the browser an app opens inside itself on a physical iPhone, such as a sign in session or `SFSafariViewController`. Its page and its Done or Cancel button are listed over the app, and a tap reaches them.
