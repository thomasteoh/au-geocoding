# Server operation

geoau is distributed as a container image containing one program. Data is held in the folder `/data`, which is not part of the image. Keys, logs and backups are held in `/private` when the server is run with `compose.yml`. No database server is required.

```
ghcr.io/thomasteoh/geoau
```

| Tag | Content |
|---|---|
| `latest`, `v1.3.0` | Releases |
| `edge` | The current state of the main branch |

Images are published for amd64 and arm64. About 1.5 GB of free memory is recommended for the server. Loading addresses takes a further 2.5 GB for about two minutes. The data folder uses 1.3 GB, or 2.6 GB while the previous version is retained, and up to 4 GB during loading.

## Installation

1. The server is started. Until data is loaded, it answers every request with status 503 and the code `no_data`.
2. The GDA2020 edition of [G-NAF](https://data.gov.au/data/dataset/geocoded-national-address-file-g-naf) is downloaded as a zip.
3. The data is loaded. The server detects the new files and begins to answer within 15 seconds.
4. A key is created.

```
docker compose up -d
docker compose run --rm -v "$PWD:/in:ro" geoau hydrate --gnaf /in/g-naf.zip
docker compose exec geoau geoau key add "Billing system"
```

The repository contains a `compose.yml` with the settings below. On systems with SELinux, a mounted folder requires the `:z` suffix (`/in:ro,z`).

| Environment variable | Purpose | Default in the image |
|---|---|---|
| `GEOAU_DIR` | Data folder | `/data` |
| `GEOAU_DB` | Database of keys and logs | `/data/geoau.db` |
| `GEOAU_LISTEN` | Address and port | `0.0.0.0:8080` |
| `GEOAU_REQUIRE_KEY` | API calls require a key | `true` |
| `GEOAU_REFRESH_DAYS` | Days between landmark updates. 0 disables them. | `0` |
| `GEOAU_BACKUP_DIR` | Folder for daily backups. The newest 14 are retained. | none |
| `GEOAU_TRUSTED_PROXY` | Addresses or ranges of trusted proxies, separated by commas | none |

Settings for sign-in are listed in [Administration](/admin/docs/admin).

An HTTPS proxy is required for public access. `X-Forwarded-For` is accepted only from the same machine and from trusted proxies. If the proxy is not listed, all visitors share one request limit. The server port must not be reachable except through the proxy when a range is trusted.

## Loading data

```
geoau hydrate [--gnaf SOURCE] [--map SOURCE] [--extra SOURCE]
```

| Option | Source | Default |
|---|---|---|
| `--gnaf` | G-NAF release: zip, folder or URL. `latest` requests the current release from data.gov.au. | The addresses already loaded, or `latest` if there are none |
| `--map` | OpenStreetMap extract: file or URL | The current [Geofabrik](https://download.geofabrik.de/australia-oceania/australia.html) extract of Australia |
| `--extra` | `enrich.tsv`, which holds street addresses and additional places from [other sources](/docs/data): file or URL | The file already loaded |

Without options, the command updates the landmarks if a newer map exists. The server does the same at the interval set by `GEOAU_REFRESH_DAYS`.

data.gov.au refuses automated downloads from some networks. In that case the zip is downloaded in a browser and supplied as a file.

New files are built beside the current files, checked, and then moved into place. The server reloads by itself. Requests made during a reload wait for up to three seconds and are not refused. The previous files are retained as `*.prev.*`. After a failure the current data stays in use, and the command can be run again.

A load stops in these cases:

- The release lacks a table, or addresses lack coordinates.
- A state is missing or loses more than 2% of its addresses. `--force` accepts a loss.
- The number of landmarks falls by more than 10%, or well-known places are not found.
- The recorded changes end at a different release from the addresses in use.

## Keys

| Mode | Behaviour |
|---|---|
| `GEOAU_REQUIRE_KEY=true` | API calls require a key. The home page search allows 1,000 lookups per day per IP address (per /64 for IPv6). |
| `GEOAU_REQUIRE_KEY=false` | Requests without a key are limited to 10 per second, in bursts of 40, with up to 100 rows per batch. |

```
geoau key add "Billing system"
geoau key list
geoau key revoke "Billing system"
```

## Shared data

The data folder can be read by other users and containers if `GEOAU_DB` and `GEOAU_BACKUP_DIR` are outside it. `compose.yml` and `deploy/podman.sh` place them in a separate folder. The database holds logged searches and must not be shared.

A further server can use the same data, mounted read-only, with its own keys:

```
docker run -d -p 127.0.0.1:8081:8080 -v /srv/geoau:/data:ro -v my-geoau:/private \
  -e GEOAU_DB=/private/geoau.db ghcr.io/thomasteoh/geoau
```

It reloads when the data is updated. Updates are made by one server or by `geoau hydrate`, with write access to the folder. The data files are mapped into memory, so servers that read the same files share the memory for them.

`history.db` and `past.db` are SQLite databases. `enrich.tsv` is text. The format of `geoau.bin` and `places.bin` is specific to geoau and can change between versions.

## Backup

| File | Content | In a backup |
|---|---|---|
| `geoau.db` | Keys, request counts, difficult searches, feedback, branding, administrators' activity | Always |
| `history.db` | Changes between G-NAF releases and between maps | Always |
| `enrich.tsv` | Street addresses and additional places from other sources | Always |
| `geoau.bin`, `places.bin` | Addresses and landmarks | With `--full` |
| `past.db` | Changes before the first release loaded, from May 2021. Optional | With `--full` |

A backup is one tar file with a checksum for each part. It can be made while the server runs. `-` writes to standard output.

```
docker compose exec -T geoau geoau backup - > geoau.tar
docker compose exec -T geoau geoau backup --full - > geoau-full.tar
```

`GEOAU_BACKUP_DIR` makes a backup every day without `--full`, about 30 MB each. Copies should be kept on another machine. Backups contain logged searches, and are to be stored accordingly.

A restore requires the server to be stopped. The whole backup is checked before any file is replaced. Existing keys are replaced only with `--force`, and the replaced files are retained as `*.prev.*`.

```
docker compose stop geoau
docker compose run --rm -T geoau restore - < geoau.tar
docker compose start geoau
```

After a restore without `--full` into an empty folder, addresses and landmarks are loaded with `geoau hydrate`.

## Migration

A full backup moves an installation to another machine, with its keys. The destination server must be stopped, or have no data.

```
docker compose exec -T geoau geoau backup --full - | ssh NEW_HOST 'cd geoau && docker compose run --rm -T geoau restore -'
```

A data folder can also be moved by copying it while the server is stopped. The folder of an installation without a container has the same layout, and can be mounted at `/data` if user 65532 can write to it.

## Updating the program

```
docker compose pull && docker compose up -d
```

If a new version cannot read the existing address file, the server answers with `no_data` and logs the reason. The current G-NAF release is then loaded again.

## Accuracy testing

```
geoau report
geoau verify
geoau check --golden golden.tsv
geoau check --sample 10000
geoau check --contract 3000
```

`report` lists low-confidence searches by frequency, and submitted feedback. `verify` checks the structure of the address file. `check` measures accuracy against a file of known answers, or against sampled addresses with deliberate errors. `--contract` tests that differences between a query and its result are always reported.

## Monitoring

| Path | Content |
|---|---|
| `/healthz` | Server status and data versions. `faults` lists a failed backup or landmark update. |
| `/metrics` | Request totals and the number of faults in Prometheus format. Available from the same machine and from trusted proxies only. |

`geoau health` returns 0 if the server is ready. The image uses it as its health check.
