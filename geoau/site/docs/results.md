# Reading a result

Every endpoint describes a place the same way.

| Field | Meaning |
|---|---|
| `id` | The G-NAF id. It is missing for streets, suburbs, postcodes, intersections, and buildings matched without a unit. |
| `type` | `address`, `street`, `suburb`, `postcode`, `intersection` or `place`. |
| `address` | The official address on one line. |
| `location` | `lat` and `lon` in GDA2020, in degrees. |
| `accuracy` | What the coordinates point to. See below. |
| `confidence` | How sure geoau is that this is the place you meant. |
| `match` | How each part of your query compares with the answer. |
| `notes` | Every correction and doubt in plain English, ready to show to a user. |
| `parts` | The address in pieces, for filling in a form. |
| `parcel` | The land parcel id, where G-NAF has one. |
| `main_address_id` | Set when this is a second address for a property. It is the id of the main one. |
| `former_id` | Set when you searched for an older version of this address. It is the old id. |
| `replaced_by` | For a retired address looked up by id, the address it became. |
| `retired` | `true` when no data supplier lists the address any more. Left out otherwise. |
| `name`, `category`, `street_address`, `address_source`, `nearest_address`, `source`, `osm_id` | For [landmarks and businesses](/docs/landmarks). |
| `bounds` | For suburbs, `[west, south, east, north]` around its addresses. |
| `distance_m` | For reverse lookups, metres from your point. |

## Status

| Status | Meaning |
|---|---|
| `ok` | There is one best answer. Check its `confidence`. |
| `ambiguous` | Several places fit equally well. Ask the user to choose from `results`. |
| `not_found` | Nothing fits. `results` is empty. |

All three come back as HTTP 200, because the request itself worked.

## Confidence

| Level | Meaning |
|---|---|
| `exact` | Everything you sent agrees, and nothing else fits. |
| `high` | One small gap or correction, such as a missing street type or one spelling mistake. |
| `medium` | Several corrections, or a part that disagrees, such as the wrong postcode. |
| `low` | The house number or street wasn't found, or several places fit. |

A house number that doesn't exist returns the street with `low` confidence. geoau never swaps in a different house.

## Retired addresses

G-NAF keeps an address after its suppliers stop listing it, often because the building was knocked down, or the block was split or renumbered. About 1 million of its records are like this. geoau finds them, because old records still use them, but adds `"retired": true` and a note, and never rates them above `medium`. If it was renamed or renumbered, you get the current address instead, with a note saying so. If a current address has the same number, you get that one. Autocomplete and reverse lookup leave retired addresses out.

## Match

Each part you sent, and any part geoau filled in, has one of these values.

| Value | Meaning |
|---|---|
| `exact` | It agrees. |
| `alias` | It is another known name for the same place. |
| `corrected` | The spelling was fixed, or the postcode was updated. |
| `in_range` | The number is inside a range, such as 12 in 10-14. |
| `inferred` | You didn't send it and geoau filled it in. |
| `not_found` | You sent it and no such thing exists there. |
| `conflict` | The answer has a different value. |

## Accuracy

Accuracy is about the coordinates and confidence is about the match. An `exact` match can still have a rough location, because G-NAF places about 3% of addresses only at their street or suburb.

| Value | The point is |
|---|---|
| `building` | On the building, unit or its entrance. |
| `property` | Inside the property. |
| `frontage` | Where the property meets the road. |
| `estimated` | Worked out from neighbouring addresses. |
| `street` | Somewhere on the street. |
| `suburb` | Somewhere in the suburb. |
| `place` | In the middle of a landmark or business. |
| `postcode` | Around the middle of the postcode's addresses. |
