# Address changes

Each quarterly G-NAF release is compared with the previous release and the differences are recorded.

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

## Changes since a release

`GET /v1/changes`

Lists changes for synchronising stored addresses.

| Parameter | Description |
|---|---|
| `since` | Release such as `2026-08`, or a date. Later releases are included. Required. |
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

`before` and `after` contain the values that differ. `recorded_from` is present when the list is incomplete. It names each state whose records begin later than `since`.

## Releases

`GET /v1/releases`

Lists the compared releases and the number of changes of each type.
