---
'e2e': minor
---

**Breaking:** Return a standard Fetch `Response` from `request`, as soon as the headers arrive.

#### Migration

```diff
  const response = await request.get('/api/orders');
- const type = response.headers['content-type'];
- const cookies = response.headers['set-cookie']?.split('\n');
- const bytes = await response.body();
+ const type = response.headers.get('content-type');
+ const cookies = response.headers.getSetCookie();
+ const bytes = await response.clone().bytes();
  const orders = await response.json();
```

- Read the body once, or call `clone()` first. `timeout` ends when the headers arrive.
- `json()` takes no type argument. Validate the result with `toMatchSchema`.
- `request.fetch` keeps the method's case, as Fetch does. Use `request.patch()` instead of `method: 'patch'`.

`request` also accepts every Fetch body, including `FormData` and streams, plus `params` and `signal`. A failed call has an [`APIRequestError.kind`](https://e2e.com/docs/reference/request#telling-failures-apart) that tells timeouts, network failures, refused redirects, and aborts apart. In `e2e mcp`, `run_code` can use `request`.
