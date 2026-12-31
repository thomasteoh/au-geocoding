# The program only. Data lives in the volume at /data: see site/docs/running.md.
#   docker build -t geoau .
# Base images are pinned by multi-arch digest. To update one: docker buildx imagetools inspect <image>:<tag>
FROM docker.io/library/rust:1.100.1-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d AS build
WORKDIR /src
# The libraries first, so that a change to geoau alone doesn't build them again.
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src /out/data /out/private/backups && echo 'fn main() {}' > src/main.rs && cargo build --release --locked && rm -rf src target/release/deps/geoau-*
COPY src ./src
COPY site ./site
RUN touch src/main.rs && cargo build --release --locked && cp target/release/geoau /out/

# No shell and no package manager; runs as user 65532.
FROM gcr.io/distroless/cc-debian12:nonroot@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f
COPY --from=build /out/geoau /usr/local/bin/geoau
# New volumes take the owner of these folders.
COPY --from=build --chown=65532:65532 /out/data /data
COPY --from=build --chown=65532:65532 /out/private /private
ENV GEOAU_DIR=/data GEOAU_LISTEN=0.0.0.0:8080 GEOAU_REQUIRE_KEY=true
VOLUME /data
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=60s CMD ["geoau", "health"]
ENTRYPOINT ["geoau"]
CMD ["serve"]
