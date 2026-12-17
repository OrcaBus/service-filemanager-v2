# The Query API as a Lambda container image, build from `app/`.
# `docker build -f filemanager-api/Dockerfile -t filemanager-api`

FROM public.ecr.aws/amazonlinux/amazonlinux:2023 AS build

RUN dnf install -y gcc gcc-c++ && dnf clean all
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
ENV PATH="/root/.cargo/bin:${PATH}"

WORKDIR /build
COPY . .
RUN CARGO_PROFILE_RELEASE_STRIP=symbols cargo build --release --locked -p filemanager-api --bins
# The app's own DuckDB installs the extensions to ensure that it matches the version and platform.
RUN target/release/install-extensions /opt/duckdb/extensions

FROM public.ecr.aws/lambda/provided:al2023

COPY --from=build /build/target/release/filemanager-api /var/runtime/bootstrap
COPY --from=build /opt/duckdb/extensions /opt/duckdb/extensions
ENV FILEMANAGER_EXTENSION_DIRECTORY=/opt/duckdb/extensions

CMD ["filemanager-api"]
