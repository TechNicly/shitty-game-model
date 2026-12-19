#!/usr/bin/env bash
# Downloads the public map collections the map model trains on into data/raw (not committed).
# Training data only: no map from here is ever played as-is.
set -euo pipefail
cd "$(dirname "$0")/../.."
mkdir -p data/raw && cd data/raw
[ -d vglc ] || git clone --depth 1 https://github.com/TheVGLC/TheVGLC vglc
[ -d boxoban ] || git clone --depth 1 https://github.com/google-deepmind/boxoban-levels boxoban
if [ ! -d dcss ]; then
  git clone --depth 1 --filter=blob:none --sparse https://github.com/crawl/crawl dcss
  git -C dcss sparse-checkout set crawl-ref/source/dat/des
fi
