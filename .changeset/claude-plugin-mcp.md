---
'e2e': patch
---

Fix the Claude Code plugin to register the e2e MCP server again. Remove an entry added by `e2e init --mcp` to avoid duplicate tools. The agent skill now uses `npx --no-install e2e`, so it never downloads a missing package.
