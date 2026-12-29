# Landmarks and businesses

[Search](/docs/search), [autocomplete](/docs/suggest) and [batch](/docs/batch) requests also match named places, including stations, hospitals, schools, shopping centres, parks, shops and restaurants. `places=false` restricts results to addresses.

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/search?q=coles+in+tunstall+square"
```

## Supported input

| Form | Example |
|---|---|
| Name | `Sydney Opera House`, `MCG` |
| Name or category, and suburb | `Officeworks Richmond VIC`, `pharmacy in Fitzroy` |
| Within a landmark | `Coles in Tunstall Square` |
| Near a landmark | `McDonalds near Melbourne Central Station` |
| Near an address | `KFC near 619 Doncaster Rd Doncaster` |
| Near an intersection | `Woolworths near the intersection of Blackburn Rd and Doncaster Rd` |
| On a street | `petrol station on Doncaster Rd, Doncaster East` |
| On a block | `cafe on Bourke St between Swanston and Elizabeth, Melbourne` |
| Between two places | `Woolworths between Box Hill and Blackburn` |
| Near a place that is itself described | `McDonalds near the Coles in Tunstall Square` |

## Location terms

| Relationship | Recognised terms |
|---|---|
| Near | near, nearby, close to, closest to, nearest to, next to, next door to, beside, behind, opposite, across from, across the road from, around the corner from, in front of, adjacent to, not far from, within walking distance of |
| Inside or at | in, at, inside, within |
| Along a street | on, along |
| Intersection | corner, cnr, intersection, junction |
| Between | between |

- All "near" terms are treated as proximity. The side of the road and the direction are not evaluated.
- Results are ordered by a combination of name match, prominence and distance. `notes` gives the distance from the reference location.
- The search radius is about 1 km from a landmark and 1.5 km from an address or intersection.
- When the reference location exists but nothing nearby matches, the reference location is returned with `low` confidence and a note.

## Response fields

Results have the type `place` and these additional fields.

| Field | Description |
|---|---|
| `name` | Name of the place. |
| `category` | Category, such as `train station` or `supermarket`. |
| `street_address` | Street address of the place, in G-NAF form. Present for about half of all places. |
| `address_source` | Source and date of `street_address`. |
| `nearest_address` | Closest G-NAF address. May belong to a neighbouring property. |
| `source` | Source of the place record. |
| `osm_id` | OpenStreetMap id. Omitted for other sources. Not a permanent identifier. |

`location` is the centre of the place. For a large site it can be some distance from an entrance.

An address takes precedence when a query fits both an address and a landmark. When several places fit, such as branches of a chain, the status is `ambiguous`.

## Sources

Most places come from OpenStreetMap. Street addresses and additional places come from Overture Maps and government datasets, loaded once in December 2026. Recently opened, closed or relocated businesses may be missing or out of date. Attribution is required. See [Data and licence](/docs/data).
