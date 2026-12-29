# Suburbs and postcodes

`GET /v1/suburbs`

Lists suburbs by name, name prefix or postcode.

| Parameter | Description |
|---|---|
| `q` | Suburb name, name prefix or four-digit postcode. |
| `state` | State filter, such as `VIC` or `Victoria`. |
| `limit` | Maximum results, 1 to 500. Default 50. |

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/suburbs?q=3121"
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/suburbs?q=richmond&state=VIC"
```

A suburb with several postcodes is returned once for each. Whole-name matches are listed first, followed by the largest suburbs.

## Validating a combination

[Search](/docs/search) compares a suburb, state and postcode. `match` reports any conflict.

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/search?suburb=Richmond&state=VIC&postcode=3000"
```

## Coverage

G-NAF contains only postcodes with physical addresses. Postcodes used solely for PO boxes and large-volume receivers are mostly absent. Five Victorian postcodes of this kind, including 3001, are included.
