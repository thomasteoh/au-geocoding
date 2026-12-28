# Keys and limits

Every API call needs a key. There's no set limit on requests, and one batch can hold 100,000 rows.

The search box on the home page works without one, up to 1,000 lookups a day from each network. Each pause in typing counts as a lookup.

Ask whoever runs this server for a key, then send it as a header.

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/search?q=36+collins+st+melbourne"
```

`X-API-Key: YOUR_KEY` works too, and so does `?key=YOUR_KEY`. A key in a URL ends up in browser history and server logs, so use a header where you can.

Don't put a key in a web page or an app, where anyone can read it. Call geoau from your own server instead.

A revoked key stops working within five seconds.
