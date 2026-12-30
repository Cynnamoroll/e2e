---
'@e2e-dev/mobile-experimental': patch
---

Fix locators finding nothing of the app a test opened while a link has put Safari, Settings, or another app in front of it on iOS. The app stays listed as hidden elements, so `expect(locator).toHaveText()` can read what it showed as it left. A locator matches them only where the app in front has no match, `getByRole` matches none of them as it matches no hidden element, and an action on one fails with `ACTION_FAILED` and names the app.
