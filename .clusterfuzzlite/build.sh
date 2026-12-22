#!/bin/bash -eu
cd "$SRC/project"

# The base image exports RUSTFLAGS="--cfg fuzzing ..." for cargo-fuzz. That breaks bolero's own cfg
# gating (it needs fuzzing_libfuzzer too), and cargo-bolero adds its flags and the sanitizer itself.
if [ "$SANITIZER" = coverage ]; then
  export RUSTFLAGS="-Cinstrument-coverage"
  sanitizer_args=()
else
  unset RUSTFLAGS
  sanitizer_args=(--sanitizer "$SANITIZER")
fi

# One test binary plus one relay script per bolero test; the scripts set BOLERO_TEST_NAME.
cargo bolero build-clusterfuzz --profile fuzz "${sanitizer_args[@]}"
tar -xf target/fuzz/clusterfuzz.tar -C "$OUT" --strip-components=1
# CFL treats every file holding the libFuzzer entry point as a target, so the test binary moves out of $OUT's top level.
mkdir "$OUT/bolero-bin"
mv "$OUT"/*.cargo "$OUT/bolero-bin/"
sed -i 's|(dirname "\$0")/|(dirname "$0")/bolero-bin/|' "$OUT"/*_fuzzer

# CFL finds a fuzz target by the string LLVMFuzzerTestOneInput inside the file; a relay script has none.
for f in "$OUT"/*_fuzzer; do
  echo "# LLVMFuzzerTestOneInput" >> "$f"
  # Seed corpus: bolero's committed __fuzz__/<name>/corpus, the same seeds the nightly run starts from.
  name=$(basename "$f" _fuzzer)
  zip -qj "$OUT/${name}_fuzzer_seed_corpus.zip" tests/__fuzz__/"${name#fuzz_}"/corpus/*
done
