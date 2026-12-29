# The controller image (RB-22, ADR-0055): the controller-only node as a static
# binary, without a shell. Build it from the repository's root:
#
#   docker build --file docker/Dockerfile --tag folo .
#
# How to run it: docs/guides/docker.md. Base images are pinned by digest; the
# tag before the digest is for people. The Rust version is rust-toolchain.toml's
# (tests/test_docker.py checks it).

# ---- The UI, which the node embeds (ADR-0035 D7). It is the same on every
# architecture, so it is built on the builder's own.
FROM --platform=$BUILDPLATFORM node:22-alpine@sha256:83d923b3c7447fd998cbada9d918d67f64efc7375a104f4ce681f0e8cd496400 AS ui
WORKDIR /src/ui
COPY ui/package.json ui/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY ui/ ./
RUN npm run build

# ---- The node. Alpine's Rust links the C library in, so the result is static.
FROM rust:1.99.0-alpine3.23@sha256:42c2519fdf75d9e34cc61a1aaf34b1a684da9bfd65fe5daefef98d92a801b001 AS node
# For the OpenSSL that musl builds compile themselves (ADR-0055 D2)
RUN apk add --no-cache make perl
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
# Embedded in the node: the built-in packs and the configuration's schema
COPY packs/ packs/
COPY specs/generated/ specs/generated/
COPY --from=ui /src/ui/dist/ ui/dist/
RUN cargo build --release --locked --package folo-node --no-default-features
# A dynamic binary wouldn't start in the last stage
RUN readelf --dynamic target/release/folo > /tmp/dynamic \
    && if grep NEEDED /tmp/dynamic; then echo "folo isn't static" >&2; exit 1; fi
RUN mkdir -p /out/opt/folo /out/data \
    && cp target/release/folo /out/opt/folo/ \
    && echo docker > /out/opt/folo/install-type

# ---- The image: no shell, no package manager, a non-root user.
FROM gcr.io/distroless/static:nonroot@sha256:8ce6dd87e9823c5b48dcfb2c8604714ccb351ce59607327bcc4957448da279b5
LABEL org.opencontainers.image.title="FOLO controller" \
      org.opencontainers.image.source="https://github.com/D-pranoy/FOLO" \
      org.opencontainers.image.licenses="MIT"
COPY LICENSE THIRD_PARTY_NOTICES /opt/folo/
COPY --from=node /out/opt/folo/ /opt/folo/
# A new volume takes this folder's owner
COPY --from=node --chown=65532:65532 /out/data/ /data/
ENV PATH=/opt/folo:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    FOLO_HOME=/data \
    FOLO_ROLE=controller \
    FOLO_LOCAL_SOURCE_ENABLED=off
# By number, so that a runtime can check that it isn't root
USER 65532:65532
WORKDIR /data
VOLUME /data
EXPOSE 8777
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s --start-interval=2s CMD ["/opt/folo/folo", "health"]
ENTRYPOINT ["/opt/folo/folo"]
