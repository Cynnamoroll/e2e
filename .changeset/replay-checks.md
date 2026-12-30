---
'e2e': minor
'@e2e-dev/core': minor
---

**Breaking:** Store `agent.act()` recordings as editable YAML files that carry their own checks, and stop replaying the old JSON recordings.

The agent now picks checks that prove the step worked, so a passing test can save a recording without an assertion after it. Each `.replay.yaml` file shows the redacted prompt, the actions, and the checks, and e2e keeps your manual edits. `agent.assert()` can save checks too, and skips the model while the screen is unchanged. Swipes the agent makes with its new `swipe_at` tool replay too.

#### Migration

1. Run the suite once with a model and without `--strict-cache`.
2. Commit the new `.replay.yaml` files and delete the `.json` files in `.e2e/cache/`.
3. Track only active recordings in `.gitignore`:

```diff
- .e2e/cache/
+ .e2e/cache/*
+ !.e2e/cache/*.replay.yaml
```

- A date the agent works out itself, such as "tomorrow", is now recorded as typed. Compute dates in the test and pass them in `params`.
- Changing an earlier `agent.act()` prompt makes the later ones in that test miss.
- Recordings replay without a configured model. `MODEL_UNAVAILABLE` names the first call that needs one.
- A custom `CacheStore` must return `trace-2` entries from `read()`. Custom executors return `verify` on a passing verdict and call `ctx.actions.typeParam(target, pointer)` with the JSON Pointer from `ctx.step.inputParams` instead of passing fresh values to `actions.type()`, which prevents replay.
- Upgrade `@e2e-dev/acp` and `@e2e-dev/decision` with `e2e`. Older versions return no checks, so their steps are never recorded.

See [Replace JSON recordings](https://e2e.com/docs/reference/config#replace-json-recordings).
