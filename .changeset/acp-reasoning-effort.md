---
'@e2e-dev/acp': patch
---

Add an `effort` setting to every ACP executor. A value the agent does not offer fails with `INVALID_CONFIG`.

```ts
codex({ model: 'gpt-6.3-astra', effort: 'high' });
```

See [Use your coding agent](https://e2e.com/docs/subscriptions#use-your-coding-agent).
