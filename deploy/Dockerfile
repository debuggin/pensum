# syntax=docker/dockerfile:1
# The Pensum server. build.sh sends the files of one commit as the build context.

FROM rust@sha256:df62ac7989cb1de3fe91497ed50fdb5148534baafcb75bdabef0a5f7b965f7a2 AS build
WORKDIR /src/pensum
COPY . .
RUN --mount=type=cache,id=pensum-cargo-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=pensum-target,target=/src/pensum/target \
    nice -n 10 cargo build --release --locked -j 4 \
 && cp target/release/pensum /pensum

FROM debian@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979
# A new volume mounted on /data takes over its owner.
RUN mkdir /data && chown 1000:1000 /data
COPY deploy/pensum.yaml /etc/pensum.yaml
COPY --from=build /pensum /usr/local/bin/pensum
ENV PENSUM_CONFIG_PATH=/etc/pensum.yaml
USER 1000:1000
WORKDIR /data
ENTRYPOINT ["/usr/local/bin/pensum"]
ARG PENSUM_COMMIT
LABEL org.opencontainers.image.title="pensum" org.opencontainers.image.revision="${PENSUM_COMMIT}"
