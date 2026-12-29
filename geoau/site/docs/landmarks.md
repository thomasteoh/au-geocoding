# Landmarks and businesses

[Search](/docs/search) and [autocomplete](/docs/suggest) also find stations, hospitals, universities, shopping centres, parks, schools, shops, cafes and other named places. There's nothing to turn on.

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/search?q=coles+in+tunstall+square"
```

| You can type | Example |
|---|---|
| A name | `Sydney Opera House`, `MCG` |
| A business and a suburb | `Officeworks Richmond VIC` |
| A business inside or near something | `Coles in Tunstall Square`, `Starbucks at Melbourne Central` |
| A kind of place near something | `cafe near Flinders Street Station`, `pharmacy in Fitzroy` |

The result has the type `place` and these extra fields.

| Field | Meaning |
|---|---|
| `name` | The place's name. |
| `category` | What it is, such as `train station` or `supermarket`. |
| `street_address` | The place's own street address, as G-NAF writes it. About half of places have one. |
| `address_source` | Who gave that address, and how old the record is. |
| `nearest_address` | The closest G-NAF address. Use it only when there's no `street_address`, because it may belong to a neighbour. |
| `source` | Where the place itself came from. |
| `osm_id` | Its OpenStreetMap id, left out for places from other sources. Don't store it as a permanent key, because it can change when someone redraws the map. |

`location` is the middle of the place, so for a large campus it can be some way from an entrance.

An address wins when the text fits both. If several places fit, such as the many branches of a chain, the status is `ambiguous` and the best few come back. Add a suburb to narrow it down.

Add `places=false` to a search, autocomplete or batch request to get addresses only.

## Where they come from

Volunteers map most of these places in OpenStreetMap, which this server can refresh weekly. Street addresses and some extra places come from a one-off load of Overture Maps and government lists. `source` and `address_source` say which, with a date.

A shop that has just opened, closed or moved may be missing or out of date. If you show or store these results you must credit OpenStreetMap contributors and the other sources. The [data page](/docs/data) has the details.
