# Search

`GET /v1/search`

Geocodes an address, street, suburb, postcode, intersection, landmark or G-NAF id. The input type is detected automatically.

## Parameters

| Parameter | Description |
|---|---|
| `q` | Query text, up to 300 bytes. |
| `unit`, `number`, `street`, `suburb`, `state`, `postcode` | Structured alternative to `q`. Any combination is accepted. |
| `limit` | Maximum results, 1 to 20. Default 5. |
| `format` | `json` (default) or `geojson`. |
| `places` | `false` excludes [landmarks and businesses](/docs/landmarks). |
| `log` | `false` excludes the query from the [search log](/docs/privacy). |

## Supported input

| Input | Interpretation |
|---|---|
| `U3 15-17 smith st, collingwood` | Unit with a number range |
| `Level 2, 36 Collins St Melbourne` | Floor, where G-NAF records it |
| `Lot 14 Old Sydney Rd Wallan` | Lot without a street number |
| `Rialto, 525 Collins St Melbourne` | Address. The building name is ignored |
| `36 Colins St Melborne` | Misspelt street and suburb |
| `36 Collins Melbourne 3001` | Missing street type and incorrect postcode |
| `Collins St Melbourne` | Street |
| `Cnr Bourke & Swanston St Melbourne` | Intersection |
| `Blackburn Rd and Doncaster Rd` | Intersection without a suburb. Street types are required |
| `Richmond Victoria`, `3121` | Suburb or postcode |
| `PO Box 12 Richmond VIC 3121` | Suburb. PO boxes have no street location |
| `Sydney Opera House` | [Landmark](/docs/landmarks) |
| `Woolworths near the corner of Blackburn Rd and Doncaster Rd` | [Landmark described by location](/docs/landmarks) |
| `GAVIC721913225` | Address with that id |

## Structured queries

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/search?number=36&street=Collins+St&suburb=Melbourne&state=VIC"
```

## Ambiguous queries

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/search?q=12+main+st"
```

The status is `ambiguous` and candidates are listed in `results`. A suburb, postcode or state narrows the search.
