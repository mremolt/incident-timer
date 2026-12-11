#!/usr/bin/env bash
# Packages release builds into dist/release/ (run after the release build):
#   linux    incident-timer-<v>-linux-x86_64.tar.gz, plus .deb/.rpm if cargo-deb/cargo-generate-rpm are installed
#   windows  incident-timer-<v>-windows-x86_64.zip, plus .msi if WiX v6 (`wix`) is installed
#   macos    incident-timer-<v>-macos-arm64.dmg      (Apple Silicon; needs the aarch64-apple-darwin build)
# Each package contains LICENSE, README.md and THIRD-PARTY-NOTICES.html (cargo-about).
# Without cargo-about the notices are skipped locally but required in CI.
set -euo pipefail
cd "$(dirname "$0")/.."

platform=${1:?usage: scripts/package.sh linux|windows|macos}
[[ $platform =~ ^(linux|windows|macos)$ ]] || { echo "unknown platform: $platform" >&2; exit 2; }
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=dist/release
stage=target/package
rm -rf "$stage" && mkdir -p "$stage" "$out"

notices=$stage/THIRD-PARTY-NOTICES.html
if command -v cargo-about >/dev/null; then
  cargo about generate --config packaging/about.toml packaging/about.hbs -o "$notices"
elif [[ -n ${CI:-} ]]; then
  echo "cargo-about is required in CI" >&2; exit 1
else
  echo "warning: cargo-about not installed, packaging without third-party notices" >&2
fi
docs=(LICENSE README.md)
[[ -f $notices ]] && docs+=("$notices")

case $platform in
  linux)
    name=incident-timer-$version-linux-x86_64
    mkdir -p "$stage/$name"
    cp target/release/incident-timer "${docs[@]}" "$stage/$name/"
    tar -C "$stage" -czf "$out/$name.tar.gz" "$name"
    if command -v cargo-deb >/dev/null; then
      cargo deb --no-build --output "$out/"
    else
      echo "warning: cargo-deb not installed, no .deb" >&2
    fi
    if command -v cargo-generate-rpm >/dev/null; then
      cargo generate-rpm --output "$out/"
    else
      echo "warning: cargo-generate-rpm not installed, no .rpm" >&2
    fi
    ;;
  windows)
    name=incident-timer-$version-windows-x86_64
    mkdir -p "$stage/$name"
    cp target/x86_64-pc-windows-msvc/release/incident-timer.exe "${docs[@]}" "$stage/$name/"
    (cd "$stage" && 7z a -tzip -bso0 "../../$out/$name.zip" "$name")
    if command -v wix >/dev/null; then
      [[ -f $notices ]] || { echo "the .msi needs THIRD-PARTY-NOTICES.html (cargo-about)" >&2; exit 1; }
      wix build -arch x64 -d "Version=$version" -d "SourceDir=$(cygpath -w "$stage/$name")" \
        -d "IconFile=$(cygpath -w packaging/icons/incident-timer.ico)" \
        -o "$out/$name.msi" packaging/windows/incident-timer.wxs
      rm -f "$out/$name.wixpdb" # WiX debug symbols, not for release
    elif [[ -n ${CI:-} ]]; then
      echo "WiX (wix) is required in CI" >&2; exit 1
    else
      echo "warning: WiX not installed, no .msi" >&2
    fi
    ;;
  macos)
    name=incident-timer-$version-macos-arm64
    app="$stage/dmg/Incident Timer.app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp packaging/icons/AppIcon.icns "$app/Contents/Resources/"
    cp target/aarch64-apple-darwin/release/incident-timer "$app/Contents/MacOS/"
    sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
    plutil -lint "$app/Contents/Info.plist"
    # Ad-hoc signature: required on Apple Silicon, but not trusted by Gatekeeper
    # (downloads still need `xattr -dr com.apple.quarantine`, see README).
    codesign --force --deep --sign - "$app"
    cp "${docs[@]}" "$stage/dmg/"
    ln -s /Applications "$stage/dmg/Applications"
    # hdiutil sometimes fails with "Resource busy" on CI runners: retry.
    for attempt in 1 2 3; do
      hdiutil create -volname "Incident Timer" -srcfolder "$stage/dmg" -ov -format UDZO \
        "$out/$name.dmg" && break
      [[ $attempt == 3 ]] && exit 1
      sleep 5
    done
    ;;
esac

ls -l "$out"
