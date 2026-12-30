---
'@e2e-dev/mobile-experimental': patch
---

Fix a tappable Android image reading as an `image` instead of a `button`. The overflow button of a toolbar and a React Native `imagebutton` now match `getByRole('button')` and `toHaveRole('button')`.
