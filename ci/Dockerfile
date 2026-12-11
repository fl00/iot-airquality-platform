# CI image: everything `make test` needs, so that jobs install nothing at run time.
# Built by the `ci-image` job when this file or ci/requirements.txt changes;
# bump CI_IMAGE_TAG in .gitlab-ci.yml at the same time.
FROM docker.io/library/influxdb:2.7@sha256:b8d940ca9376f85118260f5b6bd236b8a00b1749c3350c5578d4cde8e27f31f2 AS influx

FROM docker.io/library/rust:1.100-bookworm

ARG NEXTEST_VERSION=0.9.152
ARG LLVM_COV_VERSION=0.9.4
ARG PROTOC_VERSION=35.1
ARG NANOPB_VERSION=0.4.9
ARG CARGO_FUZZ_VERSION=0.13.2
ARG CARGO_CYCLONEDX_VERSION=0.5.10
ARG CARGO_AUDIT_VERSION=0.23.0

RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      clang libclang-rt-14-dev mosquitto nodejs python3 python3-venv unzip \
 && rm -rf /var/lib/apt/lists/*

COPY --from=influx /usr/local/bin/influxd /usr/local/bin/influxd

# nightly + cargo-fuzz: the scheduled fuzzing jobs (ingestor/fuzz, firmware/test_host/fuzz.sh)
# cargo-cyclonedx, cargo-audit: SBOM and RustSec audit of the ingestor (sbom:ingestor, audit:ingestor)
RUN rustup toolchain install nightly --profile minimal \
 && cargo install --locked --quiet cargo-fuzz --version "${CARGO_FUZZ_VERSION}" \
 && cargo install --locked --quiet cargo-cyclonedx --version "${CARGO_CYCLONEDX_VERSION}" \
 && cargo install --locked --quiet cargo-audit --version "${CARGO_AUDIT_VERSION}" \
 && rm -rf /usr/local/cargo/registry

# Prebuilt tools for the build machine's architecture (x86_64 or aarch64).
RUN rustup component add clippy rustfmt llvm-tools-preview \
 && ARCH="$(uname -m)" \
 && curl -fsSL "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-${NEXTEST_VERSION}/cargo-nextest-${NEXTEST_VERSION}-${ARCH}-unknown-linux-gnu.tar.gz" | tar -xz -C /usr/local/cargo/bin \
 && curl -fsSL "https://github.com/taiki-e/cargo-llvm-cov/releases/download/v${LLVM_COV_VERSION}/cargo-llvm-cov-${ARCH}-unknown-linux-gnu.tar.gz" | tar -xz -C /usr/local/cargo/bin

# protoc pinned to the version that generated firmware/tools/proto/air_quality_pb2.py
RUN curl -fsSL -o /tmp/protoc.zip "https://github.com/protocolbuffers/protobuf/releases/download/v${PROTOC_VERSION}/protoc-${PROTOC_VERSION}-linux-$(uname -m | sed s/aarch64/aarch_64/).zip" \
 && unzip -q /tmp/protoc.zip -d /usr/local bin/protoc 'include/*' && rm /tmp/protoc.zip

ENV NANOPB_DIR=/opt/nanopb
RUN git clone --quiet --depth 1 --branch "${NANOPB_VERSION}" https://github.com/nanopb/nanopb.git "${NANOPB_DIR}"

ENV VIRTUAL_ENV=/opt/venv PATH=/opt/venv/bin:${NANOPB_DIR}/generator:${PATH}
COPY dashboard/requirements.txt /tmp/dashboard-requirements.txt
COPY ci/requirements.txt /tmp/ci-requirements.txt
RUN python3 -m venv "${VIRTUAL_ENV}" \
 && pip install --no-cache-dir -r /tmp/dashboard-requirements.txt -r /tmp/ci-requirements.txt
# The nanopb generator otherwise compiles this module into its own directory on first use.
RUN protoc -I"${NANOPB_DIR}/generator/proto" --python_out="${NANOPB_DIR}/generator/proto" nanopb.proto
