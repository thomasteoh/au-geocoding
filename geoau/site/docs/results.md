# Response format

All endpoints use the same structure for a place.

## Fields

| Field | Description |
|---|---|
| `id` | G-NAF id. Omitted for streets, suburbs, postcodes, intersections, and buildings matched without a unit. |
| `type` | `address`, `street`, `suburb`, `postcode`, `intersection` or `place`. |
| `address` | Official address on one line. |
| `location` | `lat` and `lon` in decimal degrees, GDA2020. |
| `accuracy` | What the coordinates represent. See [Accuracy](#accuracy). |
| `confidence` | Certainty that the result is the intended place. See [Confidence](#confidence). |
| `match` | Comparison of each query component with the result. See [Match](#match). |
| `notes` | Corrections, assumptions and conflicts, as display text. |
| `parts` | Address components. |
| `parcel` | Land parcel id, where G-NAF has one. |
| `main_address_id` | Id of the primary address, when the result is a secondary address for the same property. |
| `former_id` | Id of the earlier version that matched, when the query used a superseded address. |
| `replaced_by` | The current address, for a retired address retrieved by id. |
| `retired` | `true` when no data supplier lists the address. Omitted otherwise. |
| `name`, `category`, `street_address`, `address_source`, `nearest_address`, `source`, `osm_id` | Present for [landmarks](/docs/landmarks). |
| `bounds` | `[west, south, east, north]` around the addresses of a suburb. |
| `distance_m` | Distance in metres from the requested point. Reverse geocoding only. |

## Status

| Value | Description |
|---|---|
| `ok` | One best result. |
| `ambiguous` | Several results fit equally well. Candidates are listed in `results`. |
| `not_found` | No result. `results` is empty. |

All three are returned with HTTP 200.

<h2 id="confidence">Confidence</h2>

| Value | Description |
|---|---|
| `exact` | Every supplied component agrees and no other result fits. |
| `high` | One minor omission or correction, such as a missing street type or a single misspelling. |
| `medium` | Several corrections, or a conflicting component such as an incorrect postcode, number suffix or street direction. |
| `low` | The house number or street was not found, or several results fit. |

A house number that does not exist returns the street with `low` confidence. A different house number is never substituted. Where only the suffix or the end of a range differs, such as 36Z for 36, the closest address is returned with at most `medium` or `high` confidence, `match.number` is `conflict`, and a note gives both numbers.

A level, lot, unit or other wording that is not part of the result is always listed in `notes`, and prevents `exact`.

<h2 id="match">Match</h2>

| Value | Description |
|---|---|
| `exact` | The component agrees. |
| `alias` | The component is an alternative name for the same place. |
| `corrected` | The spelling or postcode was corrected. |
| `in_range` | The number falls within a range, such as 12 in 10-14. |
| `inferred` | The component was not supplied and was derived. |
| `not_found` | The component was supplied but does not exist at that location. |
| `conflict` | The result has a different value. |

<h2 id="accuracy">Accuracy</h2>

Accuracy describes the coordinates. Confidence describes the match. An `exact` match can have an approximate location, because G-NAF places about 3% of addresses only at street or suburb level.

| Value | Position of the point |
|---|---|
| `building` | On the building, unit or its entrance |
| `property` | Within the property |
| `frontage` | Where the property meets the road |
| `estimated` | Derived from neighbouring addresses |
| `street` | On the street |
| `suburb` | Within the suburb |
| `place` | Centre of a landmark or business |
| `postcode` | Centre of the addresses in the postcode |

## Retired addresses

G-NAF retains addresses that its suppliers no longer list, typically after demolition, subdivision or renumbering. About 1 million records are in this state.

- A retired address is returned with `"retired": true`, a note, and a confidence of at most `medium`.
- An address that was renamed or renumbered resolves to its current version, with a note.
- A current address takes precedence over a retired one with the same number.
- Autocomplete and reverse geocoding exclude retired addresses.
