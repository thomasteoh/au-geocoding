# Quickstart

An address query is returned as an official address, coordinates and a confidence level.

## Request

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/search?q=36+colins+st+melborne"
```

API calls require [a key](/docs/keys). The search box on the [home page](/) does not.

## Response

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

## Handling confidence

The `confidence` of the first result determines whether it is safe to use automatically.

| Confidence | Recommended handling |
|---|---|
| `exact`, `high` | Accept. |
| `medium` | Confirm with the user. |
| `low` | Review manually. |

All fields are defined in [Response format](/docs/results).

## Client examples

```js
const r = await fetch("https://HOST/v1/search?q=" + encodeURIComponent(text), { headers: { Authorization: "Bearer " + KEY } });
const { results: [best] } = await r.json();
if (best && ["exact", "high"].includes(best.confidence)) save(best.address, best.location);
else review(best);
```

```python
import requests
r = requests.get("https://HOST/v1/search", params={"q": text},
                 headers={"Authorization": "Bearer " + KEY}).json()
best = r["results"][0] if r["results"] else None
```

## Endpoints

| Endpoint | Function |
|---|---|
| [`GET /v1/search`](/docs/search) | Geocode or validate one address or place |
| [`GET /v1/suggest`](/docs/suggest) | Autocomplete partial input |
| [`GET /v1/reverse`](/docs/reverse) | Convert coordinates to addresses |
| [`POST /v1/batch`](/docs/batch) | Geocode a CSV file or JSON array |
| [`GET /v1/suburbs`](/docs/suburbs) | List suburbs and postcodes |
| [`GET /v1/address/{id}`](/docs/address) | Retrieve an address by G-NAF id |
| [`GET /v1/changes`](/docs/changes) | List address changes between releases |
