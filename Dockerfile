# builds and runs the engine server, for people who use Docker.
# first stage, compiles the server with the full Rust toolchain.
FROM rust:1 AS build
# every following command runs in this folder.
WORKDIR /src
# copies the whole workspace, the ignore file removes target, data and secrets.
COPY . .
# builds only the server crate in release mode.
RUN cargo build --release -p server

# second stage, a small image that holds only the finished program.
FROM debian:stable-slim
# creates a user without a password and without a shell, so the server never runs as root.
RUN useradd --system --no-create-home --shell /usr/sbin/nologin engine
# copies the compiled program from the first stage.
COPY --from=build /src/target/release/server /usr/local/bin/server
# the server listens on all addresses of the container, the published port decides who can reach it.
ENV BIND_ADDR=0.0.0.0:3001
# documents the port of the server.
EXPOSE 3001
# switches from root to the limited user.
USER engine
# starts the server, API_KEY, GARNET_URL and DATABASE_URL must be passed with docker run.
CMD ["server"]