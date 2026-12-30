---
'@e2e-dev/web': patch
---

Fix element states and values:

- `toHaveValue()` and `toBeChecked()` on a `<label>` read the control it labels.
- `toHaveValue()` refuses an `<option>`, and reads custom combobox widgets.
- `aria-disabled` counts only on roles that support it.
- An open `<details>` reads as expanded.
- `toBeFocused()` passes on a custom element whose shadow root holds focus.
- `boundingBox()` includes the stroke of an SVG shape.
- `selectOption()` with an unknown option says that the option was not found.
