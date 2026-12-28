# Suburbs and postcodes

`GET /v1/suburbs`

Lists suburbs by name, by the start of a name, or by postcode.

| Parameter | Meaning |
|---|---|
| `q` | A suburb name, the first letters of one, or a four-digit postcode. |
| `state` | Only this state, such as `VIC` or `Victoria`. |
| `limit` | The most results, 1 to 500. The default is 50. |

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/suburbs?q=3121"
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/suburbs?q=richmond&state=VIC"
```

A suburb with more than one postcode appears once for each. Whole-name matches come first, then the largest suburbs.

To check that a suburb, state and postcode belong together, send them to [search](/docs/search) and read `match`.

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/search?suburb=Richmond&state=VIC&postcode=3000"
```

## Postcodes for PO boxes

G-NAF only has postcodes that contain addresses. Postcodes used only for PO boxes and large mail users are mostly missing. Five Victorian ones, such as 3001, have been added by hand.
