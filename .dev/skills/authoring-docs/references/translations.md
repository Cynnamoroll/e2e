# Translations

`docs/<lang>/<path>.mdx` mirrors `docs/<path>.mdx`. Each language folder has its own `README.md` (glossary and style) and `navigation.json`.

- English is the source of truth; normal English edits need no translation edits (the site falls back to English for missing pages and labels).
- When you move or delete an English page, or remove or rename a linked anchor, update the matching translated files and links so `pnpm docs:check` stays green.
- When you move content out of an English section whose heading stays in place, retarget the English inbound links. Leave a translated link alone only if that language has its own copy of the target page (it still holds the old content); otherwise the link falls back to English, so retarget it too.
- If you do update a translation, follow its `docs/<lang>/README.md` and match the English outline (headings, tabs, accordions by position) and code blocks.
