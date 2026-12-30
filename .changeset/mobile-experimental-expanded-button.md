---
'@e2e-dev/mobile-experimental': patch
---

Fix `toBeExpanded()` and `getByRole(role, { expanded })` on iOS for a React Native control with `accessibilityRole="button"`: the `expanded` or `collapsed` that React Native puts in its accessibility value is now read as the state, as it was for the roles UIKit does not know.
