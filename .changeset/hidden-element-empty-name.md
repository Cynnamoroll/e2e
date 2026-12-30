---
'@e2e-dev/web': patch
---

Fix `getByRole()`, `getByLabel()`, and `toHaveAccessibleName()` to compute names as Playwright does. A locator that relied on an old name can stop matching.

- An element hidden from the accessibility tree has no name.
- The text of a `status` element, the `title` of a `<time>`, and `aria-placeholder` no longer give a name.
- A `<summary>` takes its name from its content, an `<optgroup>` from its `label`, and an unlabelled file input is named "Choose File".
- The text of an icon with `role="presentation"` is left out.
- Exact `getByLabel()` finds a field whose label is hidden or holds an `aria-hidden` marker, such as "Email *". An `aria-label` wins over a `<label>`.
- `getByPlaceholder()` ignores extra whitespace.
