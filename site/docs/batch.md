# Batch geocoding

`POST /v1/batch`

Geocodes up to 100,000 rows per request. The maximum request size is 20 MB. `?places=false` restricts matching to addresses and is recommended for lists of street addresses.

## CSV

```
curl -H "Authorization: Bearer YOUR_KEY" -H "Content-Type: text/csv" \
  --data-binary @customers.csv "https://HOST/v1/batch" -o located.csv
```

Rows are returned in the original order with additional columns. Input columns are identified from the header row.

| Input columns | Handling |
|---|---|
| `address` | Used as the query. `q`, `query` and `full address` are equivalent. |
| `address` with `suburb`, `state` or `postcode` | Joined into one query. Values that `address` already ends with are not repeated. |
| `unit`, `number`, `street`, `suburb`, `state`, `postcode` | Used as separate components. `city`, `locality`, `street address` and `address1` are also recognised. |

Columns are separated by commas. UTF-8 and Windows-1252 encodings are accepted.

Added columns: `geoau_status`, `geoau_confidence`, `geoau_address`, `geoau_type`, `geoau_id`, `geoau_lat`, `geoau_lon`, `geoau_accuracy`, `geoau_notes`.

## JSON

The body is an array. Each item is a string, or an object with the structured fields of [search](/docs/search). An optional `ref` is returned unchanged with the result. An object with an unknown field is reported as an invalid row.

```
curl -H "Authorization: Bearer YOUR_KEY" -H "Content-Type: application/json" "https://HOST/v1/batch" \
  -d '["36 Collins St Melbourne", {"ref": 7, "street": "10 Smith St", "suburb": "Collingwood"}]'
```

Each entry in `results` contains a `status` and one `result`. An invalid row has the status `error` and a `message`. Other rows are unaffected.
