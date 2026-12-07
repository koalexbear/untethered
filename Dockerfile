FROM rust:1-bookworm AS build
WORKDIR /src

RUN apt-get update \
    && apt-get install -y --no-install-recommends clang \
    && rm -rf /var/lib/apt/lists/* \
    && rustup target add wasm32-unknown-unknown \
    && cargo install --locked --version 0.21.14 trunk

COPY rust-client/ rust-client/
COPY scripts/rust-web.sh scripts/rust-web.sh
# Trunk resolves the wasm-bindgen CLI version from Cargo.lock.
RUN bash scripts/rust-web.sh --release --locked

FROM nginx:stable-alpine
COPY packaging/web/nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=build /src/rust-client/web/dist/ /usr/share/nginx/html/
EXPOSE 80
