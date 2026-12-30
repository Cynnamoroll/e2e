---
'@e2e-dev/mobile-experimental': patch
---

Fix an Android text field losing its name once it holds text. A field with a hint, such as a `TextInputLayout` field or a React Native `TextInput` with a `placeholder`, keeps the hint as its name, so `getByLabel('Name')` still finds it after a `fill()`.
