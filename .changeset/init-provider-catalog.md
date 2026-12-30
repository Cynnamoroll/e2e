---
'e2e': patch
'@e2e-dev/core': patch
---

Add Claude Code (`--gateway claude-code`), Codex (`--gateway codex`), and a searchable model picker (`--model <id>`) to `e2e init`, and set up Vite apps on their own port.

It also uses the right port for Next.js next to another server, and no longer writes into a parent workspace package or breaks a `.codex/config.toml` with other tables.
