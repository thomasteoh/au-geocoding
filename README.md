# geoau

[![CI](https://github.com/thomasteoh/geoau/actions/workflows/ci.yml/badge.svg)](https://github.com/thomasteoh/geoau/actions/workflows/ci.yml)
[![Licence](https://img.shields.io/badge/licence-Apache--2.0-blue)](LICENSE)

geoau is a self-hosted geocoder for Australian addresses and landmarks. It is one program and a folder of data files, with no database server and no calls to other services when it answers a query.

- **Search.** Free text or separate fields, with misspellings, missing parts, units, lots, address ranges and intersections. Every result has a confidence level and notes on how it differs from the query.
- **Landmarks.** Places by name, and by what is near them: `Woolworths near the intersection of Blackburn Road and Doncaster Road`.
- **Autocomplete, reverse geocoding and CSV batches.**
- **History.** Address changes since May 2021, an address as at a past date, and rechecking of stored results.
- **Website.** A search page, the API documentation and an OpenAPI description, all served by the program, with its own name, logo and colour.
- **Administration.** Keys, usage and branding, with sign-in through any OpenID Connect provider.

Addresses come from [G-NAF](https://data.gov.au/data/dataset/geocoded-national-address-file-g-naf) (15.98 million current addresses in November 2026) and landmarks mostly from [OpenStreetMap](https://www.openstreetmap.org/copyright). Neither is part of this repository or the image.

## Example

```
curl -H "Authorization: Bearer $KEY" "http://127.0.0.1:8080/v1/search?q=36+colins+st+melborne"
```

```json
{
  "query": "36 colins st melborne",
  "status": "ok",
  "results": [
    {
      "id": "GAVIC721913225",
      "type": "address",
      "address": "36 Collins Street, Melbourne VIC 3000",
      "location": { "lat": -37.8136295, "lon": 144.9720833 },
      "confidence": "medium",
      "notes": ["Street name corrected to Collins Street", "Suburb corrected to Melbourne"]
    }
  ]
}
```

Some fields are left out here. [Response format](site/docs/results.md) lists them all.

## Performance

Measured in December 2026 on a 6-core server with 11 GB of memory. [docs/design.md](docs/design.md) has the method and the limits of these figures.

| | |
|---|---|
| Right first answer, 120,000 sampled addresses with deliberate errors | 99.8% |
| Address search, p50 and p99 | 0.6 and 1.4 ms |
| Searches a second over HTTP | about 22,000 |
| Address file | 1.1 GB |

## Installation

Docker with Compose, about 1.5 GB of free memory (4 GB while loading) and 5 GB of disk are needed. Images are built for amd64 and arm64.

1. Download [`compose.yml`](compose.yml) and start the server. It answers `no_data` until step 3.
   ```
   docker compose up -d
   ```
2. Download the GDA2020 zip of [G-NAF](https://data.gov.au/data/dataset/geocoded-national-address-file-g-naf).
3. Load it. This also downloads the current OpenStreetMap extract of Australia, about 1 GB.
   ```
   docker compose run --rm -v "$PWD:/in:ro" geoau hydrate --gnaf /in/g-naf.zip
   ```
4. Create a key.
   ```
   docker compose exec geoau geoau key add "My application"
   ```

The website is then at http://127.0.0.1:8080. An HTTPS proxy is required for public access. [Server operation](site/docs/running.md) covers settings, updates, backups, migration and monitoring. [`deploy/podman.sh`](deploy/podman.sh) runs the image as a systemd user service with rootless Podman.

## Documentation

| | |
|---|---|
| [Quickstart](site/docs/quickstart.md) | First request, confidence levels, client examples |
| [Search](site/docs/search.md) | Query forms and parameters |
| [Landmarks](site/docs/landmarks.md) | Places by name and by location |
| [Changes](site/docs/changes.md) | History and rechecking |
| [Administration](site/docs/admin.md) | OpenID Connect sign-in, keys, branding |
| [Server operation](site/docs/running.md) | Installation, backup, migration, monitoring |
| [Design](docs/design.md) | How it works, the alternatives measured and known gaps |
| [Data sources](docs/sources.md) | Origin, date and licence of each source |

A running server has the API pages at `/docs`. It shows Administration and Server operation to signed-in administrators only.

## Development

See [CONTRIBUTING.md](CONTRIBUTING.md). Releases are listed in [CHANGELOG.md](CHANGELOG.md), and security problems are reported as described in [SECURITY.md](SECURITY.md).

## Licence

The code is under the [Apache License 2.0](LICENSE). The data is not, and whoever runs a server must meet the terms of each source:

- **G-NAF** has its own [end user licence agreement](https://data.gov.au/data/dataset/geocoded-national-address-file-g-naf/resource/09f74802-08b1-4214-a6ea-3591b2753d30). It requires attribution, and restricts the use of addresses for sending mail.
- **OpenStreetMap** is under the Open Database Licence. Attribution is required, and a published database made from it must be shared under the same terms.

[Data and licence](site/docs/data.md) has the details and the other sources. geoau is not affiliated with Geoscape Australia, Australia Post or the OpenStreetMap Foundation.
