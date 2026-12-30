---
"@e2e-dev/dom": patch
"@e2e-dev/web": patch
---

Fix `locator.scrollTo()` on a `<textarea>` in Firefox succeeding without scrolling it. Firefox reports the default overflow of a textarea as `visible`, so the page around it scrolled instead.
