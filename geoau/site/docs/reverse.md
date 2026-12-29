# Reverse lookup

`GET /v1/reverse`

Finds the addresses closest to a point.

| Parameter | Meaning |
|---|---|
| `lat`, `lon` | The point, in degrees. Both are required. |
| `limit` | The most results, 1 to 50. The default is 1. |
| `radius` | How far to look, in metres. The default is 1,000 and the most is 100,000. |
| `format` | `json` or `geojson`. |

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/reverse?lat=-37.8136&lon=144.9721&limit=3"
```

`distance_m` is the straight line to the address point. That point is usually in the middle of the property, so the nearest address can be across the road from someone standing at a boundary.

Units at the same point count as one result. [Retired addresses](/docs/results) are left out. Addresses that G-NAF places only at a street or suburb are left out, since their points say nothing about where they are.
