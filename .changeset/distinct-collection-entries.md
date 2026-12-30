---
'e2e': patch
---

Fix value matchers that passed on different values:

- `toEqual` and `toMatchObject` need a separate match for every `Set` and `Map` entry. This is stricter than Jest and Vitest.
- `ArrayBuffer` and `DataView` compare by their bytes.
- `toMatchObject` compares `RegExp`, `URL`, `URLSearchParams`, `Headers`, `FormData`, and symbol keys instead of accepting any value.
- `toHaveLength`, `toHaveCount`, and number matchers fail at once with `INVALID_ARGUMENT` when the expected value is not a number.
