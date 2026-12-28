# The whole build and check environment: a workstation needs only Docker (TC-9). Every input is
# pinned (TC-3): the base by digest, apt by a dated snapshot, everything downloaded by sha256. The
# tree is mounted, never copied in. Base, snapshot and rustup are the pins Cartouche verified.
FROM ubuntu:26.04@sha256:c098726dd9b9733f3e885f8de0ef375206a311b0a317eadc40d347b1115fb944

# The snapshot service is HTTPS only and the base has no CA certificates, so those come from the
# live archive first. --error-on=any: apt-get update otherwise exits 0 on a failed index.
# Which versions there are, and their checksums, the snapshot alone says. The packages themselves come from the live
# archive while it still has them, and from the snapshot otherwise: that service took six seconds for each of 250, and
# answered 503 to some (2026-12-24). A file with another checksum is refused, wherever it is from.
# xvfb, fontconfig and fonts-liberation are for the tests of a real window; xclip and GTK 3 (from
# Python) are the other side of the clipboard's. dbus-daemon is the bus of the tests.
ARG APT_SNAPSHOT=20261020T000000Z
RUN apt-get update --error-on=any \
 && apt-get install -y --no-install-recommends ca-certificates \
 && printf '%s\t%s\n' http://archive.ubuntu.com/ubuntu/ "$(printf 'priority:1\ttype:deb')" \
      "https://snapshot.ubuntu.com/ubuntu/$APT_SNAPSHOT/" priority:2 > /etc/apt/mirrors \
 && sed -i 's|^URIs:.*|URIs: mirror+file:/etc/apt/mirrors|' /etc/apt/sources.list.d/ubuntu.sources \
 && printf 'Acquire::Retries "8";\n' > /etc/apt/apt.conf.d/80retries \
 && apt-get update --error-on=any \
 && apt-get install -y --no-install-recommends \
      build-essential curl git shellcheck xvfb fontconfig fonts-liberation \
      xclip python3-gi gir1.2-gtk-3.0 dbus-daemon \
 && rm -rf /var/lib/apt/lists/*

# dbus-daemon does not start for a user without a name, and the container runs as whoever has the tree: 1000 has one in the
# base, and GitHub's runner is 1001.
RUN for id in $(seq 1001 1999); do \
      printf 'user%s:x:%s:%s::/tmp:/usr/sbin/nologin\n' "$id" "$id" "$id" >> /etc/passwd || exit 1; \
    done

ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
ARG RUSTUP=1.29.2 RUSTUP_SHA256=5be191e8c70a5007074254cb74d78dbfdd25cd5a61c27de7b8e5410122ec24f4
RUN curl -fsSL -o /tmp/rustup-init "https://static.rust-lang.org/rustup/archive/$RUSTUP/x86_64-unknown-linux-gnu/rustup-init" \
 && printf '%s  /tmp/rustup-init\n' "$RUSTUP_SHA256" | sha256sum -c - \
 && chmod +x /tmp/rustup-init \
 && /tmp/rustup-init -y --no-modify-path --profile minimal --component clippy --component rustfmt \
      --default-toolchain 1.99.1 \
 && rm /tmp/rustup-init \
 && chmod -R a+rX /opt/rustup /opt/cargo

# The published binaries: minutes faster than building them.
ARG DENY=0.20.2 DENY_SHA256=9f12ed4c49936e09b48bf862b595cde2fe64fcbd9d74dfacac6131ca824c8d5f
ARG NEXTEST=0.9.146 NEXTEST_SHA256=682c21b777c333e96fd532e114d3a5a894e0729ab88d94c0a9f20f8419695428
RUN cd /tmp \
 && curl -fsSL -o deny.tgz "https://github.com/EmbarkStudios/cargo-deny/releases/download/$DENY/cargo-deny-$DENY-x86_64-unknown-linux-musl.tar.gz" \
 && curl -fsSL -o nextest.tgz "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$NEXTEST/cargo-nextest-$NEXTEST-x86_64-unknown-linux-gnu.tar.gz" \
 && printf '%s\n' "$DENY_SHA256  deny.tgz" "$NEXTEST_SHA256  nextest.tgz" | sha256sum -c - \
 && tar xzf deny.tgz --strip-components=1 -C /usr/local/bin "cargo-deny-$DENY-x86_64-unknown-linux-musl/cargo-deny" \
 && tar xzf nextest.tgz -C /usr/local/bin cargo-nextest \
 && rm deny.tgz nextest.tgz

# Only `tools/fuzz` uses this compiler: a fuzzer needs options that the stable one does not have.
ENV FUZZ_NIGHTLY=nightly-2026-12-15
RUN cargo install --locked --root /usr/local cargo-fuzz@0.13.2 \
 && rustup toolchain install "$FUZZ_NIGHTLY" --profile minimal \
 && rm -rf /opt/cargo/registry /opt/cargo/git \
 && chmod -R a+rX /opt/rustup

# The standard's own tools. Read each before adopting it, and each change before moving the commit:
# the gate wants the review in docs/tool-reviews.md (AD-7).
ARG PARANOID_TOOLS_REV=87f6dffe3ce3f27367352ee895471eed66fe138a
RUN cargo install --locked --root /usr/local \
      --git https://github.com/odclcslkrpb5k/paranoid-typescript --rev "$PARANOID_TOOLS_REV" \
      panic-sites prove-checks rust-checks \
 && rm -rf /opt/cargo/registry /opt/cargo/git

# The container runs as the workstation's user, who owns none of the image. What cargo downloads
# goes in the tree, under .cache.
ENV HOME=/tmp CARGO_HOME=/work/.cache/cargo
WORKDIR /work
CMD ["./check"]
