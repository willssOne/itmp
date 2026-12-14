#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
xcrun swiftc Catalog.swift Tests/main.swift -o "$out/checks"
"$out/checks"
xcodegen generate
xcodebuild -project PearMusic.xcodeproj -scheme PearMusic -configuration Release \
  -destination 'generic/platform=iOS' -derivedDataPath "$out/build" \
  CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO build
mkdir "$out/Payload"
app="$out/Payload/PearMusic.app"
cp -R "$out/build/Build/Products/Release-iphoneos/PearMusic.app" "$app"
plutil -insert UIBackgroundModes -json '["audio"]' "$app/Info.plist"
plutil -insert UIFileSharingEnabled -bool YES "$app/Info.plist"
plutil -insert LSSupportsOpeningDocumentsInPlace -bool YES "$app/Info.plist"
plutil -insert NSCameraUsageDescription -string 'Scan your Pear Music PC pairing code.' "$app/Info.plist"
plutil -insert NSLocalNetworkUsageDescription -string 'Control your paired PC and play its current song on this iPhone.' "$app/Info.plist"
plutil -insert NSAppTransportSecurity -json '{"NSAllowsLocalNetworking":true}' "$app/Info.plist"
plutil -lint "$app/Info.plist"
test -s "$app/Assets.car"
plutil -extract CFBundleIcons.CFBundlePrimaryIcon.CFBundleIconName raw "$app/Info.plist" | grep -qx AppIcon
test -x "$app/PearMusic"
xcrun lipo "$app/PearMusic" -verify_arch arm64
test ! -e "$app/embedded.mobileprovision"
(cd "$out" && zip -qry PearMusic.ipa Payload)
unzip -tq "$out/PearMusic.ipa"
mv "$out/PearMusic.ipa" .
