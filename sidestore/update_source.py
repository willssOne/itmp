#!/usr/bin/env python3
"""Regenerate sidestore/source.json (AltStore/SideStore source format v2).

Called by the release job in .github/workflows/pear-ios.yml after the
PearMusic.ipa asset is published. The app metadata comes from the built IPA,
the new version is placed first in apps[0].versions, and the result is written
as a GitHub contents-API payload that commits the file to main.

  update_source.py --ipa PearMusic.ipa --expect-version 2.4 \
      --api-file source-api.json --download-url URL --payload payload.json \
      [--out source.json] [--date 2026-12-18T00:00:00Z]

--api-file is the response of GET repos/OWNER/REPO/contents/sidestore/source.json?ref=main.
It supplies the current versions list and the blob sha that the PUT requires.
Top-level and app-level fields are kept in this script, so edit them here.
"""

import argparse
import base64
import datetime
import json
import os
import plistlib
import sys
import zipfile

BUNDLE_ID = "org.pearmusic.localplayer"
REPO_URL = "https://github.com/willssOne/itmp"
RAW_BASE = "https://raw.githubusercontent.com/willssOne/itmp/main/sidestore"
TINT = "#FA2D48"
MIN_OS_FALLBACK = "17.0"


def read_info(ipa_path):
    """Return the app's Info.plist from the IPA, checking it is the Pear Music app."""
    with zipfile.ZipFile(ipa_path) as archive:
        names = [
            n
            for n in archive.namelist()
            if n.startswith("Payload/") and n.count("/") == 2 and n.endswith(".app/Info.plist")
        ]
        if len(names) != 1:
            sys.exit(f"expected one Payload/*.app/Info.plist in {ipa_path}, found {len(names)}")
        info = plistlib.loads(archive.read(names[0]))
    if info.get("CFBundleIdentifier") != BUNDLE_ID:
        sys.exit(f"unexpected bundle id {info.get('CFBundleIdentifier')!r}, want {BUNDLE_ID}")
    return info


def privacy_from(info):
    """Usage descriptions present in the app, e.g. NSLocalNetworkUsageDescription."""
    return {
        key: value
        for key, value in info.items()
        if key.startswith("NS") and key.endswith("UsageDescription")
    }


def version_entry(info, size, download_url, date):
    version = info["CFBundleShortVersionString"]
    build = str(info["CFBundleVersion"])
    return {
        "version": version,
        "buildVersion": build,
        "date": date,
        "downloadURL": download_url,
        "size": size,
        "minOSVersion": info.get("MinimumOSVersion") or MIN_OS_FALLBACK,
        "localizedDescription": f"Pear Music {version} (build {build}) for iPhone.",
    }


def source_document(versions, privacy):
    icon = f"{RAW_BASE}/icon.png"
    return {
        "name": "Pear Music",
        "identifier": "org.pearmusic.source",
        "subtitle": "Pear Music for iPhone",
        "description": (
            "Updates for the Pear Music iPhone player. It plays local audio with lyrics "
            "and can pair with the Pear Music desktop app on your local network."
        ),
        "iconURL": icon,
        "website": REPO_URL,
        "tintColor": TINT,
        "apps": [
            {
                "name": "Pear Music",
                "bundleIdentifier": BUNDLE_ID,
                "developerName": "Pear Music",
                "subtitle": "Local music player",
                "localizedDescription": (
                    "Standalone player for your local audio, with synced lyrics, EQ and "
                    "Cinema view. Pairs with the Pear Music desktop app on your local network."
                ),
                "iconURL": icon,
                "tintColor": TINT,
                "category": "entertainment",
                "versions": versions,
                "appPermissions": {"entitlements": [], "privacy": privacy},
            }
        ],
    }


def load_current(api_file):
    with open(api_file, encoding="utf-8") as handle:
        envelope = json.load(handle)
    if envelope.get("encoding") != "base64":
        sys.exit(f"unexpected contents API encoding: {envelope.get('encoding')!r}")
    document = json.loads(base64.b64decode(envelope["content"]).decode("utf-8"))
    return envelope["sha"], document


def merged_versions(current, entry):
    """New version first, dropping any older entry for the same marketing version."""
    apps = current.get("apps") or []
    previous = apps[0].get("versions", []) if apps else []
    kept = [v for v in previous if v.get("version") != entry["version"]]
    return [entry] + kept


def main():
    parser = argparse.ArgumentParser(description="Regenerate SideStore source.json for a Pear Music release.")
    parser.add_argument("--ipa", required=True, help="built PearMusic.ipa")
    parser.add_argument("--expect-version", required=True, help="marketing version the IPA must have")
    parser.add_argument("--api-file", required=True, help="contents API JSON for sidestore/source.json on main")
    parser.add_argument("--download-url", required=True, help="release asset URL for PearMusic.ipa")
    parser.add_argument("--payload", required=True, help="write the contents API PUT body here")
    parser.add_argument("--out", help="also write the new source.json here")
    parser.add_argument("--date", help="ISO 8601 release date (default: now, UTC)")
    args = parser.parse_args()

    info = read_info(args.ipa)
    version = info["CFBundleShortVersionString"]
    if version != args.expect_version:
        sys.exit(f"IPA version {version} does not match expected {args.expect_version}")
    build = str(info["CFBundleVersion"])
    date = args.date or datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")

    sha, current = load_current(args.api_file)
    entry = version_entry(info, os.path.getsize(args.ipa), args.download_url, date)
    document = source_document(merged_versions(current, entry), privacy_from(info))
    text = json.dumps(document, indent=2, ensure_ascii=False) + "\n"

    if args.out:
        with open(args.out, "w", encoding="utf-8") as handle:
            handle.write(text)

    payload = {
        "message": f"Update SideStore source for Pear Music {version} ({build})",
        "content": base64.b64encode(text.encode("utf-8")).decode("ascii"),
        "sha": sha,
        "branch": "main",
    }
    with open(args.payload, "w", encoding="utf-8") as handle:
        json.dump(payload, handle)
    print(f"Pear Music {version} ({build}): {entry['size']} bytes, {len(merged_versions(current, entry))} version(s)")


if __name__ == "__main__":
    main()
