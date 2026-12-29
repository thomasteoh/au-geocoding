# Migration

Field equivalents for other geocoding services. Migration typically requires changes to the request URL and the coordinate fields.

## Australia Post postcode search

| Australia Post | geoau |
|---|---|
| `/postcode/search.json?q=richmond&state=VIC` | `/v1/suburbs?q=richmond&state=VIC` |
| `localities.locality[]` | `results[]` |
| `location` | `parts.suburb` |
| `postcode` | `parts.postcode` |
| `state` | `parts.state` |
| `latitude`, `longitude` | `location.lat`, `location.lon` |

`results` is always an array, including for a single match. Delivery point ids (DPIDs) are not available and most PO box postcodes are absent.

## Google Geocoding

| Google | geoau |
|---|---|
| `/maps/api/geocode/json?address=` | `/v1/search?q=` |
| `?latlng=` | `/v1/reverse?lat=&lon=` |
| `results[0].geometry.location.lng` | `results[0].location.lon` |
| `formatted_address` | `address` |
| `partial_match` | `confidence` other than `exact` |
| `location_type` | `accuracy` |
| `ZERO_RESULTS` | `not_found` |

## Mapbox Geocoding

| Mapbox | geoau |
|---|---|
| `/search/geocode/v6/forward?q=` | `/v1/search?q=&format=geojson` |
| `match_code` | `match` |
| `match_code.confidence` | `confidence` |
| `autocomplete=true` | `/v1/suggest` |

A [CSV batch](/docs/batch) of several hundred representative addresses can be used to compare results before migration.
