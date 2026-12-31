# Authentication and limits

API calls require a key, issued by the server operator on the [administration pages](/docs/admin) or the command line.

## Sending a key

| Method | Format |
|---|---|
| Bearer token (recommended) | `Authorization: Bearer YOUR_KEY` |
| Header | `X-API-Key: YOUR_KEY` |
| Query string | `?key=YOUR_KEY` |

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/search?q=36+collins+st+melbourne"
```

Keys sent in the query string are recorded in browser history and server logs. Keys must not be embedded in web pages or client applications. Requests from those should pass through a server that adds the key.

A revoked key stops working within five seconds.

## Limits

| Item | Limit |
|---|---|
| Requests with a key | None |
| Rows per batch | 100,000 |
| Batch request size | 20 MB |
| Home page search, without a key | 1,000 lookups per day per network |

Each autocomplete request from the home page counts as one lookup.
