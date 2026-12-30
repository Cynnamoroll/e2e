---
'e2e': minor
---

**Breaking:** Write `--ai-trace` as OpenTelemetry traces in OTLP JSON instead of the AI SDK devtools format.

#### Migration

Install the recorder first. Without it, the command exits with code 2 before any test starts.

```diff
+ npm install -D @e2e-dev/otel ai@^7.1.4
  npx e2e run --ai-trace
- npx unbox-ai runs .e2e/ai-trace.json
+ curl -H 'Content-Type: application/json' --data-binary @.e2e/ai-trace.json http://localhost:4318/v1/traces
```

See [AI traces](https://e2e.com/docs/reference/cli#output).
