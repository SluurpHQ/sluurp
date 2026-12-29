# Sluurp as a container: the release binary on a small Debian, serving the
# app in /app with its data in /data. Built by the release workflow for
# x86-64 and ARM, from the binaries it has just built.
#
#   docker run -p 8090:8090 -v sluurp-data:/data -v ./app:/app ghcr.io/sluurphq/sluurp
#
# An app of your own, baked in:
#
#   FROM ghcr.io/sluurphq/sluurp
#   COPY app /app
FROM debian:bookworm-slim

# TLS for outgoing calls (mail, payments, AI), and the OpenSSL the Linux binary links to.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates libssl3 \
 && rm -rf /var/lib/apt/lists/*

ARG TARGETARCH
COPY dist/ /tmp/dist/
RUN set -eux; \
    case "$TARGETARCH" in \
      amd64) t=x86_64-unknown-linux-gnu ;; \
      arm64) t=aarch64-unknown-linux-gnu ;; \
      *) echo "no build for $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    tar xzf "/tmp/dist/sluurp-$t.tar.gz" -C /usr/local/bin sluurp; \
    chmod 0755 /usr/local/bin/sluurp; \
    rm -rf /tmp/dist; \
    useradd --system --home /data sluurp; \
    mkdir -p /data /app; \
    chown sluurp /data /app

USER sluurp
VOLUME /data
EXPOSE 8090
ENTRYPOINT ["sluurp", "--dir", "/data"]
CMD ["serve", "--addr", "0.0.0.0:8090", "--public", "/app", "--no-hot-reload"]
