# Keys and limits

You can call the API without a key, for trying it out and for light use. A key removes the rate limit.

| | No key | With a key |
|---|---|---|
| Requests | 10 a second, with bursts of 40 | No set limit |
| Rows in a batch | 100 | 100,000 |

Ask whoever runs this server for a key, then send it as a header.

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/search?q=36+collins+st+melbourne"
```

`X-API-Key: YOUR_KEY` works too, and so does `?key=YOUR_KEY`. A key in a URL ends up in browser history and server logs, so use a header where you can.

Over the limit you get HTTP 429 and a `Retry-After` header. A revoked key stops working within five seconds.
