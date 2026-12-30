# syntax=docker/dockerfile:1
# The Pensum server. build.sh sends the files of one commit as the build context.

# The model that finds items by their meaning, and the library that runs it, each file named by its SHA-256.
FROM rust@sha256:df62ac7989cb1de3fe91497ed50fdb5148534baafcb75bdabef0a5f7b965f7a2 AS model
ADD --checksum=sha256:3a211fbea252c1e66290658f1b735b772056149f28321e71c308942cdb54b747 \
    https://github.com/microsoft/onnxruntime/releases/download/v1.24.4/onnxruntime-linux-x64-1.24.4.tgz /tmp/runtime.tgz
RUN tar -xzf /tmp/runtime.tgz -C /tmp && cp /tmp/onnxruntime-linux-x64-1.24.4/lib/libonnxruntime.so.1.24.4 /libonnxruntime.so
ADD --chmod=0444 --checksum=sha256:ad1dfee81a70f7944b9b9d1cc6e48075b832881cf33fab2f2b248be78f3f0043 \
    https://huggingface.co/onnx-community/embeddinggemma-300m-ONNX/resolve/main/onnx/model_q4.onnx /model/
ADD --chmod=0444 --checksum=sha256:599962c3143b040de2dd05e5975be3e9091dd067cacc6a8f7186e3203bab9e02 \
    https://huggingface.co/onnx-community/embeddinggemma-300m-ONNX/resolve/main/onnx/model_q4.onnx_data /model/
ADD --chmod=0444 --checksum=sha256:4dda02faaf32bc91031dc8c88457ac272b00c1016cc679757d1c441b248b9c47 \
    https://huggingface.co/onnx-community/embeddinggemma-300m-ONNX/resolve/main/tokenizer.json /model/

FROM rust@sha256:df62ac7989cb1de3fe91497ed50fdb5148534baafcb75bdabef0a5f7b965f7a2 AS source
WORKDIR /src/pensum
COPY . .

# The cache keeps what other commits were built from. Cargo tells old from new by the times of the files, which are
# those of the commit, so it would take the program of a newer commit for that of an older one. What is Pensum's own is
# therefore built anew each time; the libraries stay. A build has the cache to itself, or another could change the program
# before it is copied.
FROM source AS test
COPY --from=model /model /model
COPY --from=model /libonnxruntime.so /usr/local/lib/
RUN --mount=type=cache,id=pensum-cargo-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=pensum-target,target=/src/pensum/target,sharing=locked \
    cargo clean -p pensum \
 && PENSUM_CONFIG_PATH=/src/pensum/deploy/pensum.yaml \
    cargo test --all-features --locked -- --include-ignored

FROM source AS build
RUN --mount=type=cache,id=pensum-cargo-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=pensum-target,target=/src/pensum/target,sharing=locked \
    cargo clean --release -p pensum \
 && cargo build --release --locked \
 && cp target/release/pensum /pensum

FROM debian@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979
# A new volume mounted on /data takes over its owner.
RUN mkdir /data && chown 1000:1000 /data
# The library of the model is written in C++.
COPY --from=model /usr/lib/x86_64-linux-gnu/libstdc++.so.6 /usr/lib/x86_64-linux-gnu/libgcc_s.so.1 /usr/lib/x86_64-linux-gnu/
COPY --from=model /libonnxruntime.so /usr/local/lib/
COPY --from=model /model /model
COPY deploy/pensum.yaml /etc/pensum.yaml
COPY --from=build /pensum /usr/local/bin/pensum
ENV PENSUM_CONFIG_PATH=/etc/pensum.yaml
USER 1000:1000
WORKDIR /data
HEALTHCHECK --start-period=10m --interval=10s --timeout=5s CMD ["/usr/local/bin/pensum", "health"]
ENTRYPOINT ["/usr/local/bin/pensum"]
ARG PENSUM_COMMIT
LABEL org.opencontainers.image.title="pensum" org.opencontainers.image.revision="${PENSUM_COMMIT}"
