---
'@e2e-dev/mobile-experimental': patch
---

Fix locators finding nothing of the app while a system alert, such as a permission prompt, covers it on an iOS simulator. The app stays listed under the alert, as on a physical iPhone, and its elements take no tap until the alert is answered.
