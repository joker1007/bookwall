# syntax=docker/dockerfile:1
# check=error=true

# Bookwall production image. Build context must be the repository root so
# both client/ and server/ are available:
#
#   docker build -t bookwall .
#   docker run -d -p 8237:8237 \
#     -v bookwall-config:/config \
#     bookwall
#
# /config holds the SQLite databases, the Active Storage attachments, AND
# the SECRET_KEY_BASE. The entrypoint generates a fresh secret on the
# very first boot and writes it to /config/secret_key_base; subsequent
# starts reuse it. Mount /config as a named volume (or bind-mount a host
# path) so the data — and signed session cookies — survive container
# replacement.
#
# Thruster listens on $PORT (8237) and proxies to Falcon on TARGET_PORT
# (3000). 8237 was chosen to stay clear of the usual 80 / 8080 / 8000
# self-hosted soup so the container can sit alongside other services
# without a port-mapping dance.

ARG RUBY_VERSION=4.0.3

# -------- Stage 1: build the React client --------
FROM node:26-slim AS client_build
WORKDIR /client
# Node 25+ no longer ships corepack, so install the pnpm pinned by
# packageManager in package.json.
COPY client/package.json client/pnpm-lock.yaml client/pnpm-workspace.yaml ./
RUN npm install -g "$(node -p 'require("./package.json").packageManager')"
# pnpm-workspace.yaml points at patches/, so it must be present before install
# or foliate-js would ship unpatched.
COPY client/patches ./patches
RUN pnpm install --frozen-lockfile
COPY client/ ./
RUN pnpm build

# -------- Stage 2: prepare Rails server --------
FROM docker.io/library/ruby:${RUBY_VERSION}-slim AS server_base
WORKDIR /rails

RUN apt-get update -qq && \
  apt-get install --no-install-recommends -y \
  curl libjemalloc2 libvips sqlite3 poppler-utils poppler-data && \
  ln -s /usr/lib/$(uname -m)-linux-gnu/libjemalloc.so.2 /usr/local/lib/libjemalloc.so && \
  rm -rf /var/lib/apt/lists /var/cache/apt/archives

ENV RAILS_ENV="production" \
  BUNDLE_DEPLOYMENT="1" \
  BUNDLE_PATH="/usr/local/bundle" \
  BUNDLE_WITHOUT="development:test" \
  LD_PRELOAD="/usr/local/lib/libjemalloc.so"

FROM server_base AS server_build

RUN apt-get update -qq && \
  apt-get install --no-install-recommends -y \
  build-essential git libvips libyaml-dev libssl-dev pkg-config && \
  rm -rf /var/lib/apt/lists /var/cache/apt/archives

COPY server/Gemfile server/Gemfile.lock ./
RUN bundle install && \
  rm -rf ~/.bundle/ "${BUNDLE_PATH}"/ruby/*/cache "${BUNDLE_PATH}"/ruby/*/bundler/gems/*/.git && \
  bundle exec bootsnap precompile -j 1 --gemfile

COPY server/ ./

# Mount the React build under public/ui so Thruster serves the static
# assets and the SpaController fallback finds public/ui/index.html.
COPY --from=client_build /client/dist /rails/public/ui

RUN bundle exec bootsnap precompile -j 1 app/ lib/

# -------- Stage 3: final image --------
FROM server_base

RUN groupadd --system --gid 1000 rails && \
  useradd rails --uid 1000 --gid 1000 --create-home --shell /bin/bash && \
  mkdir -p /config && \
  chown rails:rails /config

# Both Active Storage and every SQLite database live under /config so a
# single mounted volume captures the entire writable state of the app.
ENV BOOKWALL_DATA_DIR=/config
VOLUME ["/config"]

USER 1000:1000

COPY --chown=rails:rails --from=server_build "${BUNDLE_PATH}" "${BUNDLE_PATH}"
COPY --chown=rails:rails --from=server_build /rails /rails

ENTRYPOINT ["/rails/bin/docker-entrypoint"]

# Thruster's default write timeout (30s) is a deadline for the whole response,
# so book downloads larger than the client can pull in 30s get cut off.
ENV HTTP_PORT="8237" \
  TARGET_PORT="3000" \
  FALCON_INSTANCES="4" \
  HTTP_WRITE_TIMEOUT="0"
EXPOSE 8237
# bin/docker-server boots both the web server (Thruster + Falcon) and
# the SolidQueue worker in the same container. Override the CMD with
# ./bin/thrust or ./bin/jobs to split them into separate containers.
CMD ["./bin/docker-server"]
