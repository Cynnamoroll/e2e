---
'e2e': patch
'@e2e-dev/core': patch
---

Fix agent steps:

- Keep `agent.act` within `maxInputTokens` with large `params`, and within `maxModelCalls` on its last turn.
- Shorten the history on Anthropic's context limit error instead of failing, and report a 429 from Amazon Bedrock as `MODEL_PROVIDER_FAILED`.
- Let a step repeat one action on purpose, such as "increment the counter seven times".
- Insert text at the caret when the agent's `type` tool gets `replace: false`.
- Fail when the agent types into a native `<select>`, instead of reporting success.
- Report invalid agent settings as `INVALID_CONFIG` instead of `POLICY_DENIED`.
