# geoau product plan

Updated 29 December 2026. This replaces the earlier plan, which kept Go and SQLite.

## Goal

One service that finds and checks Australian addresses well enough to replace commercial address APIs. It should be fast, easy to call and easy to run.

## Decisions

| Question | Decision |
|---|---|
| Name | geoau, for now |
| Language and storage | Rust, with one memory-mapped data file. `geoau/docs/design.md` has the tests behind this. |
| AI fallback | Removed. Answers are fast and repeatable. |
| Query logging | Searches with a `medium`, `low`, `ambiguous` or `not_found` answer are kept for 90 days without the caller's address or key. This replaces the older rule that search text is never stored. |
| Geocortex and ArcGIS compatibility | Not needed |
| Sending mail and delivery point ids | Not needed |
| Suburb and postcode lookup | As complete as Australia Post's, apart from PO box postcodes |
| Who can use it | Open. Invited users first is the recommendation. |
| Domain | Open |

## What makes it better

| Common complaint | geoau |
|---|---|
| A score with no meaning | Four confidence levels, each with one action, and a plain-English note for every change |
| A nearby house returned as if it were right | The street is returned, marked `low` |
| A silent guess between places with the same name | `ambiguous`, with the list |
| Coordinates with no quality | `accuracy` says what the point is on |
| Separate products for search, validation, autocomplete and bulk | One result format for all of them |
| A second call for details after autocomplete | Suggestions are complete results |
| Bulk jobs that need code | Post a CSV, get the same CSV back with new columns |

## Phases

1. **Engine, API, website and docs.** Built, in `geoau/`.
2. **Private release.** Run beside the current system, invite users, and read the difficult search log each week.
3. **Replace the current system.** Turn off the Go services and their weekly map refresh once nothing calls them.
4. **More data.** Build straight from the G-NAF download. Add census areas, council areas and PO box postcodes. Add landmarks if the log shows demand.
5. **Open sign-up,** if wanted. It needs self-service keys, quotas, terms and support.

## Targets

| Target | Measured |
|---|---|
| Right first time on 99.5% of sampled searches | 99.83% of 120,000 |
| Fewer than 0.1% confident wrong answers | 0.001% |
| Search p50 under 10 ms and p99 under 50 ms at 16 connections | 0.6 ms and 2.4 ms |
| 1,000 searches a second on this server | about 22,000 |

These use addresses sampled from G-NAF. Phase 2 has to repeat them with addresses real users type.
