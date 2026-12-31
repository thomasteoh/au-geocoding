# Changelog

## 1.3.0

- The Server operation and Administration manuals are shown to signed-in administrators only, under `/admin/docs`. Without a sign-in provider they are read in the repository.
- The administration pages have an overview, grouped navigation and a consistent header. Keys moved from `/admin` to `/admin/keys`.
- On small screens, the documentation and administration pages have a menu that stays at the top.

## 1.2.0

- Administration pages at `/admin` for keys, usage, difficult searches, feedback and activity, with OpenID Connect sign-in.
- Branding: name, accent colour, contact link, logo and browser tab icon, on the administration pages or with `geoau brand`.
- Keys, logs and backups can be kept apart from the data, so that other users and containers can read the data. `compose.yml` and `deploy/podman.sh` now do this. To move an existing Compose installation, make a backup before the update and restore it after.
- Several servers can use one data folder, mounted read-only.
- The repository is now `thomasteoh/geoau`, and holds geoau only. The Go services it replaced are in the history, up to tag `v1.1.0`.
- The image is now `ghcr.io/thomasteoh/geoau`. It was `ghcr.io/thomasteoh/au-geocoding/geoau` up to 1.0.0, and `ghcr.io/thomasteoh/geoau/geoau` for 1.1.0.
- `deploy.sh` is now `deploy/podman.sh`, for any account, port and folder.

## 1.1.0

- Address changes from May 2021 and landmark changes from 2014, in the optional file `past.db`.
- `GET /v1/address/{id}?at=` returns an address as at a past date.
- `POST /v1/recheck` compares stored results with the current data.
- `GET /v1/landmark/{osm_id}/history` and `GET /v1/changes?of=landmarks`.
- Search responses include the G-NAF release.

## 1.0.0

- First release as a container image. `hydrate`, `backup` and `restore` load, save and move the data.
