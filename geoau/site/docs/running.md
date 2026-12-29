# Running a server

geoau is one program and one data file. There is no database server to install.

```
geoau build --from gnaf.db --out data/geoau.bin --release "G-NAF November 2026"
geoau serve --listen 127.0.0.1:8080
```

`gnaf.db` is a SQLite copy of the G-NAF tables. Building takes about two minutes and 2.5 GB of memory. The result is about 1.1 GB, and the server works best with that much memory free.

| Setting | Environment variable | Default |
|---|---|---|
| `--data` | `GEOAU_DATA` | `data/geoau.bin` |
| `--places` | `GEOAU_PLACES` | `data/places.bin` |
| `--history` | `GEOAU_HISTORY` | `data/history.db` |
| `--db` | `GEOAU_DB` | `data/geoau.db` |
| `--listen` | `GEOAU_LISTEN` | `127.0.0.1:8080` |
| `--require-key` | `GEOAU_REQUIRE_KEY` | off |

Put a proxy with HTTPS in front. geoau believes `X-Forwarded-For` only from a proxy on the same machine.

## Keys

With `--require-key`, API calls need a key and the home page's search box gets 1,000 lookups a day for each IP address (each /64 for IPv6). Without it, anyone can make 10 requests a second, in bursts of 40, with up to 100 rows in a batch.

```
geoau key add "Billing system"
geoau key list
geoau key revoke "Billing system"
```

## Updating the data

`scripts/refresh-places.sh` downloads the current OpenStreetMap extract for Australia and rebuilds the landmarks. If `enrich.tsv` is in the data folder, its street addresses and extra places are laid over the map. It checks the result before using it and keeps the old file if anything looks wrong. It takes a few minutes and suits a weekly job.

For a new G-NAF release:

```
scripts/new-release.sh gnaf.db "path/to/G-NAF/Standard" "G-NAF February 2027"
```

This builds the new data file, records what changed since the current one, and puts the new file in place. It keeps the old file until you delete it. The `Standard` folder holds the files that link old addresses to new ones. Restart the server afterwards.

## Improving results

```
geoau report
geoau check --golden data/golden.tsv
geoau check --sample 10000
```

`report` lists the hardest searches, most frequent first, and what users reported. `check` measures accuracy against a file of known answers, or against addresses sampled from the data and misspelt on purpose. Run it before and after any change to matching.

## Watching it

`/healthz` says whether the server is up and which data it has. `/metrics` has request totals for Prometheus. Back up `geoau.db`, which holds the keys. The data file can always be rebuilt.
