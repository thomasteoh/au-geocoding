# What is logged

geoau keeps the searches it had trouble with, so they can be fixed.

| Kept | For how long |
|---|---|
| The text of a search that came back `medium`, `low`, `ambiguous` or `not_found`, with its best answer and how many times it was sent | 90 days |
| Anything you send to [feedback](/docs/feedback) | 90 days |
| Daily totals for each endpoint and result | Until deleted |

These records don't include your IP address, your key or the time of day. Searches answered `exact` or `high` aren't kept, and neither is anything sent to autocomplete, reverse lookup or suburbs.

An address can still identify someone. Add `log=false` to a search to leave it out.

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/search?q=12+smith+st+nowhere&log=false"
```

Batches follow the same rules and don't have the `log` option yet.

This page covers geoau itself. A web server or proxy in front of it may keep its own logs.
