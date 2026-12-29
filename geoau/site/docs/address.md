# Address by id

`GET /v1/address/{id}`

Returns one address by G-NAF id.

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/address/GAVIC721913225"
```

The response is the address object itself, without a `results` array. An unknown id returns HTTP 404.

G-NAF ids persist between quarterly releases. A retired address is returned with `"retired": true`. If it was renamed or renumbered, `replaced_by` contains the current address. See [Address changes](/docs/changes).
