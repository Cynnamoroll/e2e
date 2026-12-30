---
'@e2e-dev/mobile': patch
---

Add a way to run inside an `agent-device` session you already have open, and leave it open afterwards.

```bash
AGENT_DEVICE_SESSION=<name> e2e run --target ios
```

See [session](https://e2e.com/docs/reference/mobile#session).
