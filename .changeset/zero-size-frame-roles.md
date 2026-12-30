---
'@e2e-dev/dom': patch
'@e2e-dev/web': patch
---

Fix `getByRole()` inside a `frameLocator()` matching nothing when the `<iframe>` has no size, such as `width: 0; height: 0`. Only an iframe that is not rendered, through `display: none` or `visibility: hidden`, still hides its content from role queries.
