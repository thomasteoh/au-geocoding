# Reverse geocoding

`GET /v1/reverse`

Returns the addresses closest to a point.

| Parameter | Description |
|---|---|
| `lat`, `lon` | Coordinates in decimal degrees. Required. |
| `limit` | Maximum results, 1 to 50. Default 1. |
| `radius` | Search radius in metres. Default 1,000, maximum 100,000. |
| `format` | `json` (default) or `geojson`. |

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/reverse?lat=-37.8136&lon=144.9721&limit=3"
```

`distance_m` is the straight-line distance to the address point, which is usually the centre of the property. Near a boundary, the closest point can belong to a property across the road.

Units that share a point are returned as one result. [Retired addresses](/docs/results) and addresses located only at street or suburb level are excluded.
