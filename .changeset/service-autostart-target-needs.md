---
'e2e': patch
---

Add `autoStart` and `needs` to services, so a service starts only for the targets that need it and can use other services.

```ts
const seed = defineService({
  needs: { backend },
  autoStart: false,
  async *start({ services }) {
    yield { user: await services.backend.createUser('ada') };
  },
});
// in the config: services: { backend, seed }, targets: [{ engine, needs: { seed } }]
```

A target that does not list an `autoStart: false` service in `needs` gets `undefined` for it. See [Start a service only for targets that need it](https://e2e.com/docs/services#start-a-service-only-for-targets-that-need-it).
