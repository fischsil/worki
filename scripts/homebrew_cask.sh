#!/bin/sh
# Prints the Homebrew cask for a release:
# scripts/homebrew_cask.sh <version> <sha256 of the Apple silicon DMG> <sha256 of the Intel DMG>.
# The release workflow writes it to Casks/worki.rb in fischsil/homebrew-tap.
set -eu
version=$1
arm_sha256=$2
intel_sha256=$3

cat <<EOF
cask "worki" do
  arch arm: "aarch64", intel: "x64"

  version "$version"
  sha256 arm:   "$arm_sha256",
         intel: "$intel_sha256"

  url "https://github.com/fischsil/worki/releases/download/v#{version}/worki_#{version}_#{arch}.dmg"
  name "worki"
  desc "Run coding agents in parallel, each in its own git worktree and sandbox"
  homepage "https://fischsil.github.io/worki/"

  livecheck do
    url :url
    strategy :github_latest
  end

  auto_updates true
  depends_on macos: :ventura

  app "worki.app"

  zap trash: [
    "~/Library/Application Support/worki",
    "~/Library/Caches/io.fibe.worki",
    "~/Library/Preferences/io.fibe.worki.plist",
    "~/Library/Saved Application State/io.fibe.worki.savedState",
    "~/Library/WebKit/io.fibe.worki",
  ]
end
EOF
