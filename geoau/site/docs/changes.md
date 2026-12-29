# Changes over time

G-NAF comes out every three months. geoau compares each release with the one before it and keeps what changed.

## One address

`GET /v1/address/{id}/history`

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/address/GAVIC719511637/history"
```

| Field | Meaning |
|---|---|
| `current` | The address as it is now, or `null` if it's retired and nothing replaced it. |
| `versions` | Each id the address has had since 2018, oldest first, with its dates and what changed. Empty if it has only had one. |
| `changes` | What geoau recorded between releases, in the form below. |
| `recorded_from` | The first release geoau has for that state. It knows of no changes before it, other than those in `versions`. |

When an address is renamed or renumbered, G-NAF retires its id and issues a new one. [Search](/docs/search) follows the link: look up the old address and you get the current one, with a note and the old id in `former_id`.

## Everything since a date

`GET /v1/changes`

Use this to keep a stored list of addresses up to date.

| Parameter | Meaning |
|---|---|
| `since` | Required. A release such as `2026-08`, or a date. Releases after that month are included. |
| `state` | One state, such as `VIC`. |
| `type` | One or more types from the table below, separated by commas. |
| `limit` | 1 to 1,000. The default is 100. |
| `after` | The `next` value from the page before. |

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/changes?since=2026-08&state=VIC&type=retired,moved"
```

Keep asking with `after` until `next` is `null`.

| Type | Meaning |
|---|---|
| `added` | New in this release. `replaces` holds the old id if it's a new version of an older address. |
| `retired` | No supplier lists it any more. `replaced_by` holds the new id, if there is one. |
| `returned` | It was retired and is listed again. |
| `removed` | The record is gone from G-NAF altogether. |
| `moved` | Its coordinates shifted by more than a metre. `distance_m` says how far. |
| `edited` | The address text, building name or land parcel changed under the same id. |

`before` and `after` show what differs. If `recorded_from` appears, the list is incomplete: it names each state whose records start later than your `since`.

## Releases

`GET /v1/releases` lists the releases geoau has compared, with how many changes of each type it found.
