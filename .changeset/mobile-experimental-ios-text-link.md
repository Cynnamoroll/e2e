---
'@e2e-dev/mobile-experimental': patch
---

Fix `getByRole('link')` and `toHaveRole('link')` on iOS for a text that its app marks as a link, such as a React Native `Text` with `accessibilityRole="link"`. It read as plain text.
