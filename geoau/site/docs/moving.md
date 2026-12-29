# Moving from another service

Most code needs two changes, the URL and where it reads the coordinates.

## Australia Post postcode search

| Australia Post | geoau |
|---|---|
| `/postcode/search.json?q=richmond&state=VIC` | `/v1/suburbs?q=richmond&state=VIC` |
| `localities.locality[]` | `results[]` |
| `location` | `parts.suburb` |
| `postcode` | `parts.postcode` |
| `state` | `parts.state` |
| `latitude`, `longitude` | `location.lat`, `location.lon` |

`results` is always a list, even with one match. geoau has no delivery point ids (DPIDs), and most PO box postcodes are missing.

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

Compare the two services on your own addresses before you switch. A [CSV batch](/docs/batch) of a few hundred rows is enough to see where they differ.
