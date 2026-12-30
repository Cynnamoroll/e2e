---
'@e2e-dev/mobile-experimental': patch
---

Fix `getByRole('heading')` on a physical iPhone failing with `LOCATOR_AMBIGUOUS` for a React Native `Text` with `accessibilityRole="header"`. The words that iOS lists again under such a text read as a second heading.
