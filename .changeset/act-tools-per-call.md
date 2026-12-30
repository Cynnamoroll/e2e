---
'e2e': patch
'@e2e-dev/core': patch
---

Add a `tools` option on `agent.act` for a tool that only one step needs, and let configured tools use running `services`.

```ts
await agent.act('enter the verification code', {
  tools: { readInbox: defineTool(/* ... */) },
});
```

In the config, write a tool as `({ services }) => defineTool(...)` to reach a service. See [Project tools](https://e2e.com/docs/tools#pass-a-tool-to-one-call).
