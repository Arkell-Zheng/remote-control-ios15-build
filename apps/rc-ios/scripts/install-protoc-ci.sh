#!/usr/bin/env bash
# Intel macOS runners otherwise build Homebrew's protobuf and its dependencies from source.
set -euo pipefail

version=32.1
sha256=95a1e03847cf7057b2db1b68fb92685c3cd9d14e777a879475663adc13989cd7
work="$(mktemp -d "${RUNNER_TEMP:?}/rc-protoc.XXXXXX")"
zip="$work/protoc.zip"
curl --fail --location --retry 3 --max-time 90 -o "$zip" \
  "https://github.com/protocolbuffers/protobuf/releases/download/v${version}/protoc-${version}-osx-universal_binary.zip"
printf '%s  %s\n' "$sha256" "$zip" | shasum -a 256 -c -
unzip -q "$zip" -d "$work"
test -s "$work/include/google/protobuf/descriptor.proto"
"$work/bin/protoc" --version
printf '%s\n' "$work/bin" >> "${GITHUB_PATH:?}"
printf 'PROTOC=%s\nPROTOC_INCLUDE=%s\n' "$work/bin/protoc" "$work/include" >> "${GITHUB_ENV:?}"
