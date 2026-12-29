# Server operation

geoau consists of one executable and its data files. No database server is required.

## Installation

```
geoau build --from gnaf.db --out data/geoau.bin --release "G-NAF November 2026"
geoau serve --listen 127.0.0.1:8080
```

`gnaf.db` is a SQLite copy of the G-NAF tables. A build takes about two minutes and 2.5 GB of memory. The resulting file is about 1.1 GB, and an equivalent amount of free memory is recommended.

| Setting | Environment variable | Default |
|---|---|---|
| `--data` | `GEOAU_DATA` | `data/geoau.bin` |
| `--places` | `GEOAU_PLACES` | `data/places.bin` |
| `--history` | `GEOAU_HISTORY` | `data/history.db` |
| `--db` | `GEOAU_DB` | `data/geoau.db` |
| `--listen` | `GEOAU_LISTEN` | `127.0.0.1:8080` |
| `--require-key` | `GEOAU_REQUIRE_KEY` | off |

An HTTPS proxy is required for public access. `X-Forwarded-For` is trusted only from a proxy on the same machine.

## Keys

| Mode | Behaviour |
|---|---|
| `--require-key` | API calls require a key. The home page search allows 1,000 lookups per day per IP address (per /64 for IPv6). |
| Default | Requests without a key are limited to 10 per second, in bursts of 40, with up to 100 rows per batch. |

```
geoau key add "Billing system"
geoau key list
geoau key revoke "Billing system"
```

## Data updates

`scripts/refresh-places.sh` downloads the current OpenStreetMap extract for Australia and rebuilds the landmarks. If `enrich.tsv` is in the data folder, its street addresses and additional places are applied to the map. The result is validated before use, and the existing file is retained if validation fails. The script takes a few minutes and is suitable for a weekly schedule.

To load a new G-NAF release:

```
scripts/new-release.sh gnaf.db "path/to/G-NAF/Standard" "G-NAF February 2027"
```

The script builds the new data file, records changes from the current file, and replaces it. The previous file is retained. The `Standard` folder contains the links between former and current addresses. A server restart is required.

A build stops if addresses lack coordinates. A comparison stops if a state is missing, or loses more than 2% of its addresses; `--force` as the last argument accepts the loss. An interrupted run is completed by running the script again. `geoau verify` checks a data file at any time.

## Accuracy testing

```
geoau report
geoau check --golden data/golden.tsv
geoau check --sample 10000
geoau check --contract 3000
```

`report` lists low-confidence searches by frequency, and submitted feedback. `check` measures accuracy against a file of known answers, or against sampled addresses with deliberate errors. `--contract` tests that differences between a query and its result are always reported.

## Monitoring and backup

| Path | Content |
|---|---|
| `/healthz` | Server status and data versions |
| `/metrics` | Request totals in Prometheus format. Available from the same machine only. |

`geoau.db` contains the keys and logs and requires backup. The address and landmark files can be rebuilt.
