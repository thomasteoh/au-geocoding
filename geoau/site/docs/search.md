# Search

`GET /v1/search`

Finds addresses, streets, suburbs, postcodes, intersections and G-NAF ids. You don't have to say which one you're sending.

| Parameter | Meaning |
|---|---|
| `q` | The whole address as text, up to 300 bytes. |
| `unit`, `number`, `street`, `suburb`, `state`, `postcode` | Use these in place of `q` if you already have the parts. Send any of them. |
| `limit` | The most results to return, 1 to 20. The default is 5. |
| `format` | `json`, or `geojson` for mapping tools. |
| `log` | `false` keeps this query out of the [difficult search log](/docs/privacy). |
| `places` | Send `false` to leave out [landmarks and businesses](/docs/landmarks). |

## What it understands

| You send | It finds |
|---|---|
| `U3 15-17 smith st, collingwood` | A unit, with its number range |
| `Level 2, 36 Collins St Melbourne` | The floor, if G-NAF has it |
| `Lot 14 Old Sydney Rd Wallan` | A lot with no street number |
| `Rialto, 525 Collins St Melbourne` | The address. The building name is skipped |
| `36 Colins St Melborne` | Spelling mistakes in the street, suburb or both |
| `36 Collins Melbourne 3001` | A missing street type and a wrong postcode |
| `Collins St Melbourne` | The street |
| `Cnr Bourke & Swanston St Melbourne` | An intersection |
| `Richmond Victoria`, `3121` | A suburb or postcode |
| `PO Box 12 Richmond VIC 3121` | The suburb, because a PO box has no street location |
| `GAVIC721913225` | The address with that id |

It doesn't find businesses or landmarks. "Sydney Opera House" returns nothing.

## Separate fields

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/search?number=36&street=Collins+St&suburb=Melbourne&state=VIC"
```

## Several matches

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/search?q=12+main+st"
```

The status is `ambiguous` and `results` lists the candidates. Adding a suburb, postcode or state settles it.
