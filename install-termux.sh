#!/data/data/com.termux/files/usr/bin/bash
set -euo pipefail

REPO="NixlekRaven/MovieBox-Nixlek-Official"
ASSET="MovieBox-Nixlek_Termux_arm64.tar.gz"
BINARY="moviebox-nixlek"

if [ "$(uname -m)" != "aarch64" ]; then
  echo "MovieBox-Nixlek Termux builds currently support 64-bit ARM Android (aarch64) only."
  exit 1
fi

if [ -z "$PREFIX" ] || [[ "$PREFIX" != *"/com.termux/files/usr" ]]; then
  echo "This installer must be run inside the Termux app."
  exit 1
fi

for command_name in curl tar sha256sum awk install grep cut; do
  if ! command -v "$command_name" >/dev/null 2>&1; then
    echo "Missing command: $command_name"
    echo "Run: pkg install curl coreutils tar"
    exit 1
  fi
done

tmp_dir="$(mktemp -d)"
trap 'rm -rf "$tmp_dir"' EXIT

echo "Checking the latest MovieBox-Nixlek release..."
release_json="$(curl -fsSL --retry 3 "https://api.github.com/repos/$REPO/releases/latest")"
tag="$(printf '%s\n' "$release_json" | grep -m1 '"tag_name":' | cut -d '"' -f4)"
if [ -z "$tag" ]; then
  echo "Could not determine the latest release tag."
  exit 1
fi

base_url="https://github.com/$REPO/releases/download/$tag"
echo "Downloading MovieBox-Nixlek $tag for Termux ARM64..."
curl -fL --retry 3 "$base_url/$ASSET" -o "$tmp_dir/$ASSET"
curl -fL --retry 3 "$base_url/SHA256SUMS" -o "$tmp_dir/SHA256SUMS"

expected="$(awk -v name="$ASSET" '$2 == name { print $1; exit }' "$tmp_dir/SHA256SUMS")"
if [ -z "$expected" ]; then
  echo "The release checksum file does not contain $ASSET."
  exit 1
fi

actual="$(sha256sum "$tmp_dir/$ASSET" | awk '{ print $1 }')"
if [ "$actual" != "$expected" ]; then
  echo "Checksum verification failed. The downloaded archive will not be installed."
  exit 1
fi

mkdir -p "$tmp_dir/extracted"
tar -xzf "$tmp_dir/$ASSET" -C "$tmp_dir/extracted"
if [ ! -f "$tmp_dir/extracted/$BINARY" ]; then
  echo "The release archive does not contain $BINARY."
  exit 1
fi

install -Dm755 "$tmp_dir/extracted/$BINARY" "$PREFIX/bin/$BINARY"
echo
echo "MovieBox-Nixlek $tag installed successfully."
"$PREFIX/bin/$BINARY" --version
echo "Run '$BINARY' to start."
