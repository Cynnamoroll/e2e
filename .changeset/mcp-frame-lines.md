---
'e2e': patch
---

Update `e2e mcp`:

- Fold hidden elements and long lists in large screens. Folded elements still work by ID and in `run_code`.
- Write test lines for actions inside iframes, with `screen.frameLocator()`.
- Keep sessions apart when `--max-sessions` is above 1.
