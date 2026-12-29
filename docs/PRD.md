# Australian geocoding service: product plan

Status: draft, 2026-12-29. Items marked **Decision** need Thomas's answer.

## Goal

A service that applications call to geocode Australian addresses reliably and
quickly, in place of the geocoder behind a Geocortex or ArcGIS site, Australia
Post's postcode search, and similar paid APIs. It has a public website, an API,
and a full documentation site.

## Is today's system fit for that?

The data and matching are. The service around them is not.

| Need | Today | Verdict |
|---|---|---|
| Finds the right address | 99% of 805 searches from 161 real addresses in all states, with typos and missing parts | Good; needs a larger, independent test set |
| Says when it is unsure | `match` on address answers since 2026-12-28 | Good; ambiguous suburbs still not flagged |
| Speed | 17/s at 4 concurrent, 25/s at 16; p50 150-520 ms, p99 1-2 s (6 cores, resolver only) | **Not fit** |
| API for others to build on | No version prefix, POST only, no OpenAPI file; no match returns 400 | **Not fit** |
| Replaces an ArcGIS locator | No compatible endpoint | **Missing** |
| Replaces a postcode lookup | Data is loaded; no endpoint | **Missing** |
| Website and documentation | A sign-in console, off by default, and an old demo page | **Missing** |
| Running it | One server, no app.db backups, thin metrics, not reachable publicly | **Not fit** |

## What it can and cannot replace

| Service | Replaceable? |
|---|---|
| ArcGIS locator used by Geocortex / VertiGIS | Yes, through an ArcGIS-compatible `GeocodeServer`. The map viewer itself is not replaced |
| Australia Post postcode and suburb search | Mostly. ABS postal areas and G-NAF cover street postcodes; PO-box-only postcodes come from a small hand-kept table |
| Address autocomplete for forms | Yes |
| Bulk geocoding of files | Yes, once batches run as background jobs |
| Australia Post delivery point IDs (DPID), AMAS certification, bulk mail discounts | **No.** These need the Postal Address File, which only comes through Australia Post's AMAS programme or a licensed reseller |
| Proof that mail can be delivered to an address | **No.** The open G-NAF licence allows generating mailing addresses only when each is checked against another source. The site and docs must say so |

## Design

**One program, one data file.** Merge the resolver and the API into a single
binary. Two services add a network hop, a second parser, a wire contract and a
start-up order, and exist to keep accounts apart from address data. Packages and
separate database files keep that boundary: `engine` never sees a caller.

    HTTP: /v1, ArcGIS compatibility, website, docs, console
      -> accounts: keys, quotas, organisations (app.db)
      -> engine: parse -> find street -> find number -> score (geo.db, read only)

**Street-first data.** Each of the 531,037 streets is stored once; addresses
point to their street. Measured on the full dataset: address data 7.1 GB to
2.3 GB; address lookup 55-166 ms to 1-2.5 ms warm; suburb lookup about 50 ms to
under 1 ms. Raw G-NAF moves to a build-only file, so the served file is about
2.8 GB and fits in memory.

**No language model in address lookup.** Answers must be repeatable and fast.
The model fallback is removed from `/v1`, not just switched off.

**Keep:** the parser and its tests, spelling correction, aliases, intersections,
units and lots, reverse geocoding, boundaries, verify and swap, the weekly
refresh, accounts and API keys. **Freeze:** SAML, SCIM and passkeys stay as they
are; no new work. **Drop:** the language model rung, the old demo page.

## API

| Endpoint | Purpose |
|---|---|
| `GET /v1/geocode?q=` or fields | Best matches for an address, street, suburb, postcode or corner |
| `GET /v1/autocomplete?q=` | Suggestions while typing, down to house number, each with an ID |
| `GET /v1/reverse?lat=&lon=` | Nearest addresses, plus suburb and postcode |
| `GET /v1/addresses/{id}` | One address by ID; a retired ID says so |
| `GET /v1/localities?q=&state=` | Suburb and postcode search |
| `POST /v1/batches`, `GET /v1/batches/{id}` | Background jobs, JSON or CSV |
| `/arcgis/rest/services/Australia/GeocodeServer` | `findAddressCandidates`, `suggest`, `reverseGeocode`, `geocodeAddresses` |

- Nothing found is `200` with an empty list. `400` is only for a bad request.
- Every match carries a `confidence` of `exact`, `high`, `low`, the `match`
  detail, a precision and the data version. Only `exact` and `high` are safe to
  accept unattended; the test set measures how often that is true.
- `/v1` never breaks in place. An OpenAPI file is the source for the reference
  docs and is tested against the server.
- Search text is not stored or logged. The per-request log becomes daily totals.

## Website and documentation

- **Home:** what it does, a live search box with a map, coverage, limits.
- **Documentation:** quick start, authentication, a guide per task (validate a
  form, geocode a spreadsheet, choose a confidence level), reference generated
  from OpenAPI, errors, data sources and licences, changelog. Migration guides
  for ArcGIS/Geocortex and for Australia Post postcode search.
- **Console:** sign up or sign in, keys, usage. Built on the existing one.
- **Status:** uptime, data dates.

Served by the same binary from embedded files, with no outside scripts or fonts.
Map tiles need a source we may use publicly; self-hosted OpenStreetMap tiles fit
the no-outside-calls rule.

## Targets

| | Target | Today |
|---|---|---|
| Top answer right, clean addresses | 99.5% on 10,000+ | 99% on 805 |
| `exact`/`high` answers that are wrong | under 0.1% | not measured |
| Geocode p50 / p99, 16 concurrent | 10 / 50 ms | 519 / 1,953 ms |
| Autocomplete p99 | 30 ms | 2-7 ms on 5 probes |
| Throughput on the current server | 1,000/s | 25/s |
| Ready after restart | under 5 s | about 10 s |

The accuracy set needs addresses as people type them, from outside G-NAF, such
as public government lists that carry coordinates. Addresses sampled from G-NAF
only prove that we can find our own rows.

## Phases

Each ends with a branch to review and a check against live.

1. **Engine.** Street-first data and the single binary. Gate: the same or better
   answer on the golden set and 10,000 sampled addresses, and the speed targets.
2. **API v1.** Endpoints, confidence, OpenAPI, large accuracy set.
3. **Compatibility.** ArcGIS endpoint tested with a real Geocortex/VertiGIS or
   ArcGIS client; postcode search.
4. **Website and docs.** Including migration guides.
5. **Going public.** Backups with a tested restore, monitoring and alerts, log
   rotation, abuse limits, load test, domain. Then background batches.

Place search ("Sydney Opera House") follows phase 5: the services being replaced
are used for addresses.

## Decisions

1. **Who may use it?** Recommended: invited users first, with keys issued by
   hand; open sign-up later. Open sign-up from the start brings abuse handling,
   support, terms and possibly billing into phase 5.
2. **Which Geocortex or ArcGIS product and version must it plug into,** and is
   there one to test against? This sets which parts of the ArcGIS API matter.
3. **Is any use of Australia Post for mail delivery** (DPID, barcodes, bulk
   mail)? If so, that part needs a licensed supplier alongside this.
4. **Name and domain.** Recommended for now: `geocode.teoh.co`.

## Risks

- One server means an outage stops everything. The single binary and small file
  make a second server cheap; decide once there are outside users.
- ArcGIS clients differ in what they send. Only a real client proves it.
- OpenStreetMap data carries share-alike terms. Address answers use G-NAF alone;
  place data stays in its own table and is attributed.
- PO-box-only postcodes are the weakest data and need an open source.
