# Batch and CSV

`POST /v1/batch`

Finds up to 100,000 addresses in one request.

## A spreadsheet

Save it as CSV and send the file. The same rows come back in the same order, with new columns on the end.

```
curl -H "Authorization: Bearer YOUR_KEY" -H "Content-Type: text/csv" \
  --data-binary @customers.csv "https://HOST/v1/batch" -o located.csv
```

geoau reads the header row to find the address.

| Your columns | What happens |
|---|---|
| `address` | Used as it is. `q`, `query` and `full address` work too. |
| `address` with `suburb`, `state` or `postcode` | Joined together. |
| `unit`, `number`, `street`, `suburb`, `state`, `postcode` | Used as separate parts. `city`, `locality`, `street address` and `address1` are understood. |

The new columns are `geoau_status`, `geoau_confidence`, `geoau_address`, `geoau_type`, `geoau_id`, `geoau_lat`, `geoau_lon`, `geoau_accuracy` and `geoau_notes`. Filter on `geoau_confidence` to find the rows that need checking.

## JSON

Send an array. Each item is a string, or an object with the same fields as [search](/docs/search). Add a `ref` of your own and it comes back with the answer.

```
curl -H "Authorization: Bearer YOUR_KEY" -H "Content-Type: application/json" "https://HOST/v1/batch" \
  -d '["36 Collins St Melbourne", {"ref": 7, "street": "10 Smith St", "suburb": "Collingwood"}]'
```

Each entry in `results` has a `status` and one `result`. A row geoau can't read gets the status `error` and a `message`, and the other rows carry on.

The largest request is 20 MB.

Add `?places=false` to the URL to match addresses only. Do this when you are cleaning a list of street addresses.
