#!/bin/bash -eu
cd "$SRC/project"

# One test binary plus one relay script per bolero test; the scripts set BOLERO_TEST_NAME.
cargo bolero build-clusterfuzz --profile fuzz --sanitizer address
tar -xf target/fuzz/clusterfuzz.tar -C "$OUT" --strip-components=1

# CFL finds a fuzz target by the string LLVMFuzzerTestOneInput inside the file; a relay script has none.
for f in "$OUT"/*_fuzzer; do
  echo "# LLVMFuzzerTestOneInput" >> "$f"
  # Seed corpus: bolero's committed __fuzz__/<name>/corpus, the same seeds the nightly run starts from.
  name=$(basename "$f" _fuzzer)
  zip -qj "$OUT/${name}_fuzzer_seed_corpus.zip" tests/__fuzz__/"${name#fuzz_}"/corpus/*
done
