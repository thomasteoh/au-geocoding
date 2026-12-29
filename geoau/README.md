# geoau

Australian address search from one program and one data file. It finds addresses, streets, suburbs, postcodes and intersections, completes them as you type, looks up coordinates, and processes CSV files.

- `src/` is the server and builder. `site/` is the website and docs, compiled into the program.
- `docs/design.md` explains the design, with the measurements behind it.
- `bench/` holds the lookup and storage experiments, and a load tester.
- `scripts/smoke.py` tests every endpoint and page of a running server, and `scripts/landmarks.py` its landmarks. `scripts/compare.py` compares results with the older geocoder.

```
cargo build --release
target/release/geoau hydrate --gnaf g-naf.zip   # the GDA2020 zip from data.gov.au
target/release/geoau serve
```

Then open http://127.0.0.1:8080.

To run the published image, see `compose.yml` and `site/docs/running.md`, which also covers loading data, keys, backups and moving to another machine. Data is never part of the repository or the image. `.github/workflows/geoau.yml` publishes `ghcr.io/thomasteoh/au-geocoding/geoau:edge` from main, and `:latest` from a tag such as `geoau/v1.0.0`.

After changing how matching works, run `geoau check --contract 3000`, `geoau check --golden tests/unsure.tsv`, `geoau check --sample 10000` and `geoau check --golden FILE` and compare with `docs/design.md`.
