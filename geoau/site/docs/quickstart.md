# Quickstart

Send an address as someone typed it. You get back the official address, its coordinates, and how sure geoau is.

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/search?q=36+colins+st+melborne"
```

```json
{
  "query": "36 colins st melborne",
  "status": "ok",
  "results": [
    {
      "id": "GAVIC721913225",
      "type": "address",
      "address": "36 Collins Street, Melbourne VIC 3000",
      "location": { "lat": -37.8136295, "lon": 144.9720833 },
      "accuracy": "property",
      "confidence": "medium",
      "match": { "number": "exact", "street": "corrected", "street_type": "exact", "suburb": "corrected" },
      "notes": ["Street name corrected to Collins Street", "Suburb corrected to Melbourne"],
      "parts": { "building": "The Melbourne Club", "number": "36", "street": "Collins Street", "suburb": "Melbourne", "state": "VIC", "postcode": "3000" },
      "parcel": "2\\PS845639"
    }
  ],
  "took_ms": 0.08
}
```

You need [a key](/docs/keys) for API calls. To try it without one, use the search box on the [home page](/).

## Decide what to do with the answer

Read `confidence` on the first result.

| Confidence | What to do |
|---|---|
| `exact` or `high` | Use it. |
| `medium` | Show it and ask "Did you mean this?" |
| `low` | Don't use it without a person checking. |

That's enough for most uses. [Reading a result](/docs/results) covers the rest.

## In code

```js
const r = await fetch("https://HOST/v1/search?q=" + encodeURIComponent(text), { headers: { Authorization: "Bearer " + KEY } });
const { results: [best] } = await r.json();
if (best && ["exact", "high"].includes(best.confidence)) save(best.address, best.location);
else askTheUser(best);
```

```python
import requests
r = requests.get("https://HOST/v1/search", params={"q": text},
                 headers={"Authorization": "Bearer " + KEY}).json()
best = r["results"][0] if r["results"] else None
```

## Pick an endpoint

| You want to | Use |
|---|---|
| Find or check an address | [`GET /v1/search`](/docs/search) |
| Suggest addresses as someone types | [`GET /v1/suggest`](/docs/suggest) |
| Turn coordinates into an address | [`GET /v1/reverse`](/docs/reverse) |
| Process a list or a spreadsheet | [`POST /v1/batch`](/docs/batch) |
| Look up suburbs and postcodes | [`GET /v1/suburbs`](/docs/suburbs) |
