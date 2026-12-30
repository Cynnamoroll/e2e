---
'e2e': patch
'@e2e-dev/core': patch
'@e2e-dev/web': patch
---

Add `{ within }` to `screen.locator()` on the web, to search with CSS or XPath inside another locator.

```ts
const row = screen.getByRole('row').filter({ hasText: 'Coffee' });
const price = screen.locator('td.price', { within: row });
```

See [locator](https://e2e.com/docs/reference/web#locator).
