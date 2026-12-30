---
'@e2e-dev/decision': patch
---

Add support for diffs up to 450 kB in `decisionFilter`, when you turn on Jev's long context.

```ts
decisionFilter({
  model: typeSafeAi.decisionModel('jev-latest'),
  providerOptions: { typesafe: { longContext: true } },
});
```

See [Test filters](https://e2e.com/docs/filters).
