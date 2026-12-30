---
'@e2e-dev/decision': patch
---

Fix `decisionExecutor()`:

- It no longer types the full stop that ends an instruction.
- It can upload a file through a button that opens a file chooser.
- `vision: false` on `agent.assert` wins over the executor's `vision: true`, and `vision: 'only'` fails with `POLICY_DENIED` when no screenshot is available.
