---
'e2e': minor
---

**Breaking:** Reduce the bundled agent skills to `e2e` and `create-verification-skill`, and remove the `e2e guide` command, the `e2e://guide/{topic}` MCP resources, and the `migrate-to-e2e` skill.

#### Migration

```diff
- npx e2e guide writing-tests
+ cat node_modules/e2e/skills/e2e/SKILL.md
```

The skill points to the full docs in `node_modules/e2e/docs/`. `e2e init` and `e2e upgrade` remove the retired reference files from existing projects.
