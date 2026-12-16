# Local builds retain upstream defaults; CI supplies the GHCR mirrors.
ARG MEDIA_HUB_NODE_IMAGE=node:22-bookworm-slim
ARG MEDIA_HUB_RUST_IMAGE=rust:1-bookworm
ARG MEDIA_HUB_DEBIAN_IMAGE=debian:bookworm-slim

FROM ${MEDIA_HUB_NODE_IMAGE} AS web
WORKDIR /src/apps/web-ui
COPY apps/web-ui/package.json apps/web-ui/package-lock.json ./
RUN npm ci
COPY apps/web-ui/ ./
RUN npm run build:browser

FROM ${MEDIA_HUB_RUST_IMAGE} AS rust-build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY apps/desktop/ apps/desktop/
RUN cargo build --locked --release -p media-hub-server

FROM ${MEDIA_HUB_DEBIAN_IMAGE}
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl ffmpeg tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd -g 10001 mediahub && useradd -r -u 10001 -g 10001 -d /var/lib/media-hub mediahub \
    && install -d -o 10001 -g 10001 -m 0700 /var/lib/media-hub /media \
    && touch /var/lib/media-hub/.volume /media/.volume \
    && chown 10001:10001 /var/lib/media-hub/.volume /media/.volume
COPY --from=rust-build /src/target/release/media-hub-server /usr/local/bin/media-hub-server
COPY --from=web /src/apps/web-ui/dist-browser/ /opt/media-hub/web/
WORKDIR /opt/media-hub
USER 10001:10001
EXPOSE 8080
HEALTHCHECK --interval=15s --timeout=5s --start-period=30s --retries=4 CMD curl --fail --silent --max-time 4 http://127.0.0.1:8080/api/v1/health >/dev/null || exit 1
ENTRYPOINT ["/bin/sh", "-c", "umask 077; exec /usr/local/bin/media-hub-server \"$@\"", "--"]
CMD ["/var/lib/media-hub/server.json"]
