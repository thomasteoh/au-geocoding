# Address by id

`GET /v1/address/{id}`

Returns one address by its G-NAF id, for refreshing addresses you've stored.

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/address/GAVIC721913225"
```

Unlike the other endpoints, this returns the place itself, with no `results` list around it. An unknown id is HTTP 404.

G-NAF is updated every three months and keeps an address's id between releases. A retired address still answers here, with `"retired": true`. Store the `address` text as well, so you can search again.
