# Installs Antigravity CLI into ~/.local/bin the way Google's installer
# (antigravity.google/cli/install.sh) does, checked against the release manifest's checksum, but
# without its `agy install` step, which edits the shell profile.
set -eu
base=https://antigravity-cli-auto-updater-974169037036.us-central1.run.app
case "$(uname -s)" in
  Darwin) os=darwin ;;
  Linux) os=linux ;;
  *) echo "Antigravity CLI doesn't run on $(uname -s)." >&2; exit 1 ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) arch=x64 ;;
  aarch64 | arm64) arch=arm64 ;;
  *) echo "Antigravity CLI doesn't run on $(uname -m)." >&2; exit 1 ;;
esac
platform="${os}_${arch}"
if [ "$os" = linux ] && { ls /lib/ld-musl-* >/dev/null 2>&1 || ldd /bin/ls 2>&1 | grep -q musl; }; then
  platform="${platform}_musl"
fi
fetch() {
  if command -v curl >/dev/null; then curl -fsSL --retry 3 "$@"; else wget -q -O - "$1"; fi
}
manifest=$(fetch "$base/manifests/$platform.json")
field() { printf '%s' "$manifest" | sed -n 's/.*"'"$1"'"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p'; }
url=$(field url)
sum=$(field sha512)
[ -n "$url" ] && [ -n "$sum" ] || { echo "Couldn't read Antigravity CLI's release manifest." >&2; exit 1; }
echo "Installing Antigravity CLI $(field version)…"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fetch "$url" > "$tmp/download"
if command -v sha512sum >/dev/null; then
  actual=$(sha512sum "$tmp/download" | cut -d ' ' -f 1)
else
  actual=$(shasum -a 512 "$tmp/download" | cut -d ' ' -f 1)
fi
[ "$actual" = "$sum" ] || { echo "The Antigravity CLI download doesn't match its checksum." >&2; exit 1; }
case "$url" in
  *.tar.gz*) tar -xzf "$tmp/download" -C "$tmp" antigravity && binary="$tmp/antigravity" ;;
  *) binary="$tmp/download" ;;
esac
mkdir -p "$HOME/.local/bin"
cp "$binary" "$HOME/.local/bin/agy"
chmod +x "$HOME/.local/bin/agy"
"$HOME/.local/bin/agy" --version
