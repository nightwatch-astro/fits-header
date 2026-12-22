FROM gcr.io/oss-fuzz-base/base-builder-rust
# cargo-bolero builds the bolero harnesses (tests/fuzz_*.rs) as libFuzzer targets. Same version as ci-workflows fuzz.yml.
RUN cargo install --locked --no-default-features --features libfuzzer --version 0.13.5 cargo-bolero
COPY . $SRC/project
WORKDIR $SRC/project
COPY .clusterfuzzlite/build.sh $SRC/
