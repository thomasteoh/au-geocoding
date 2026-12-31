# Contributing

Bug reports and pull requests are welcome. For a larger change, an issue first avoids wasted work.

## Reporting a wrong result

The issue should give the query, the result, the expected address and the release shown at `/healthz`. Personal information must be left out: an address nearby with the same problem will do.

An address that is wrong in the source data has to be corrected there. G-NAF errors go to [Geoscape Australia](https://geoscape.com.au/), and landmark errors can be fixed on [OpenStreetMap](https://www.openstreetmap.org/).

## Building

The Rust version is in the [Dockerfile](Dockerfile). A C compiler is needed for SQLite.

```
cargo build --profile fast      # quick to build, nearly as fast as a release build
target/fast/geoau --dir data hydrate --gnaf g-naf.zip
target/fast/geoau --dir data serve
```

| Folder | Content |
|---|---|
| `src/` | The program: loading, searching and serving |
| `site/` | The website and documentation, compiled into the program |
| `docs/` | Design and data sources |
| `scripts/` | Tests against a running server, and one-off data preparation |
| `tests/` | Searches with known answers |
| `bench/` | The lookup and storage experiments behind the design, and a load tester |
| `deploy/` | A systemd service for rootless Podman |

## Checks

These need no data, and CI runs them on every pull request:

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

A change to how searches are matched also needs these, with data loaded. The results are compared with those in [docs/design.md](docs/design.md) and given in the pull request.

```
geoau check --contract 3000
geoau check --golden tests/unsure.tsv
geoau check --sample 10000
scripts/smoke.py http://127.0.0.1:8080 KEY
scripts/landmarks.py http://127.0.0.1:8080 KEY
```

A change to sign-in or the administration pages needs `scripts/admin.py target/fast/geoau data`, which includes a sign-in provider that sends forged and expired answers.

Data files, and anything derived from them, must not be committed. Documentation is written in the third person and in Australian English.

Contributions are accepted under the [Apache License 2.0](LICENSE).

## Releasing

1. The version is set in `Cargo.toml` and `site/openapi.json`, and `CHANGELOG.md` gets a section for it. CI checks that they agree.
2. After the merge, a tag such as `v1.2.0` on `main` publishes the image as `:v1.2.0` and `:latest`. Each change on `main` publishes `:edge`.
