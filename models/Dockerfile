# The model gate (#515, #999, #1196): TLC over Bridge.tla, Detach.tla, Tickets.tla
# and their mutant configurations.
#
#   docker build -f models/Dockerfile --target check models      # model + mutants
#   docker build -f models/Dockerfile --target tlc -t strop-tlc models   # TLC + python3 (trace validation)
#
# The base image is pinned by digest and tla2tools.jar by release and SHA-256,
# the same pins as the gripsack model gate. TLC runs while the image builds, so
# no run debris reaches the checkout.
FROM eclipse-temurin:21-jre@sha256:7a65df4b22d2de92d4e04056e884f3b9122d70b21e2847fd66084278bd0ce037 AS tlc
ARG TLA_TOOLS_VERSION=1.7.4
ARG TLA_TOOLS_SHA256=936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88
RUN apt-get update && apt-get install -y --no-install-recommends python3 && rm -rf /var/lib/apt/lists/*
ADD --chmod=0644 --checksum=sha256:${TLA_TOOLS_SHA256} https://github.com/tlaplus/tlaplus/releases/download/v${TLA_TOOLS_VERSION}/tla2tools.jar /tla/tla2tools.jar
RUN chmod 0755 /tla

FROM tlc AS check
ARG TLC_WORKERS=8
ARG TLC_JOBS=4
ENV TLC_WORKERS=$TLC_WORKERS TLC_JOBS=$TLC_JOBS
WORKDIR /work
COPY . ./models
RUN sh models/check.sh /tla/tla2tools.jar
