---
'@e2e-dev/mobile': minor
---

**Breaking:** Remove the `swipe` tool from `mobileTools()`. The agent's built-in `swipe_at` replaces it, and its swipes replay without a model.

#### Migration

Remove references to the tool, then record steps that used it again:

```diff
- const { swipe, ...tools } = mobileTools(iphone);
+ const tools = mobileTools(iphone);
```
