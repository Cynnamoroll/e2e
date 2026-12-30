---
'@e2e-dev/mobile-experimental': patch
---

Fix `toBeExpanded()` and the `expanded` state never matching on Android. A control that sets `accessibilityState={{ expanded }}` in React Native, an expandable Compose control, and a view that sets the Android 16 expanded state now read as expanded or collapsed.
