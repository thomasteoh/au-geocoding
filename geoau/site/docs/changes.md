# Change history

Each quarterly G-NAF release is compared with the previous release and the differences are recorded. Records start with the release of May 2021. Landmarks are compared each time the map is updated, usually weekly. Landmark records start in January 2014, with one map per year until December 2026.

| Task | Endpoint |
|---|---|
| Verify stored matches | [`POST /v1/recheck`](#recheck-stored-matches) |
| Retrieve an address as at a past date | [`GET /v1/address/{id}?at=`](#address-at-a-past-date) |
| Retrieve the history of one address | [`GET /v1/address/{id}/history`](#address-history) |
| Retrieve the history of one landmark | [`GET /v1/landmark/{osm_id}/history`](#landmark-history) |
| List all changes since a date | [`GET /v1/changes`](#changes-since-a-release) |

## Recheck stored matches

`POST /v1/recheck`

Compares matches stored earlier with the current data. The body is a JSON array of up to 100,000 objects.

| Field | Description |
|---|---|
| `id` | G-NAF id, or the `osm_id` of a landmark. Required. |
| `address`, `lat`, `lon` | Stored values, compared with the current ones. |
| `since` | Release or date of the match, such as `2025-02`. Values not supplied are taken from that release. Applies to addresses only. |

The `release` field of a [search](/docs/search) response is suitable for storage as `since`.

```
curl -H "Authorization: Bearer YOUR_KEY" -H "Content-Type: application/json" \
  -d '[{"id":"GAACT714850593","since":"2026-05"}]' "https://HOST/v1/recheck"
```

Results are returned in the order sent.

| `status` | Description |
|---|---|
| `same` | No difference. |
| `changed` | Same id, with a different address or location. |
| `replaced` | The id was retired and `current` contains the address or landmark under its new id. |
| `retired` | The address is no longer listed and no replacement was found. |
| `removed` | The address was deleted from G-NAF, or the landmark from the map. |
| `unknown` | The id has never been recorded. |

`changed` lists the values that differ: `id`, `address` or `location`. `distance_m` contains the distance when the location differs by more than one metre. `current` contains the current result or `null`.

## Address at a past date

`GET /v1/address/{id}?at=2023-06`

Returns the address as listed in the latest release at that date.

| Field | Description |
|---|---|
| `release` | Release the values belong to. |
| `listed` | `false` if the address was not listed at that date. |
| `address`, `location`, `accuracy`, `building`, `parcel` | Values in that release. |

Coordinates are in GDA2020 and correct to within one metre. Smaller movements are not recorded. A date before the first recorded release returns HTTP 400.

## Address history

`GET /v1/address/{id}/history`

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/address/GAVIC719511637/history"
```

| Field | Description |
|---|---|
| `current` | Current address, or `null` if it was retired without replacement. |
| `versions` | Every id assigned to the address since 2018, oldest first, with dates and changes. Empty if there has been only one. |
| `changes` | Changes recorded between releases, in the format below. |
| `recorded_from` | First release recorded for the state. Earlier changes appear only in `versions`. |

When an address is renamed or renumbered, G-NAF retires its id and issues a new one. A [search](/docs/search) for the former address returns the current one, with the earlier id in `former_id`.

## Landmark history

`GET /v1/landmark/{osm_id}/history`

`osm_id` is the value returned with a landmark, such as `node/123456`. The response contains `current`, `changes` and `recorded_from`, as for an address. A landmark drawn again under a new OpenStreetMap id is followed to that id.

The records describe the map. A landmark appears as `added` when it was first mapped, which may be years after it opened, and as `removed` when it was deleted or marked as closed. Coverage in early maps is sparse. Landmarks added from other sources have no history.

## Changes since a release

`GET /v1/changes`

Lists changes for synchronising stored addresses.

| Parameter | Description |
|---|---|
| `since` | Release such as `2026-08`, or a date. Later releases are included. Required. |
| `of` | `addresses` (default) or `landmarks`. |
| `state` | State filter, such as `VIC`. |
| `type` | Comma-separated change types. |
| `limit` | Results per page, 1 to 1,000. Default 100. |
| `after` | `next` value from the previous page. |

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/changes?since=2026-08&state=VIC&type=retired,moved"
```

Pagination is complete when `next` is `null`.

| Type | Description |
|---|---|
| `added` | New in the release. `replaces` contains the former id, where applicable. |
| `retired` | No longer listed by any supplier. `replaced_by` contains the new id, where applicable. |
| `returned` | Previously retired and listed again. |
| `removed` | Deleted from G-NAF. |
| `moved` | Coordinates changed by more than one metre. `distance_m` contains the distance. |
| `edited` | Address text, building name, lot, land parcel, main address or accuracy changed under the same id. |

Landmark changes have the types `added`, `removed`, `moved` and `edited`, and contain `map`, the date of the map, instead of `release`.

`before` and `after` contain the values that differ. `recorded_from` is present when the list is incomplete. It names each state whose records begin later than `since`.

## Releases

`GET /v1/releases`

Lists the compared releases with the number of changes of each type, and the dates of the compared maps.
