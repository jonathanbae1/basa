#!/usr/bin/env python3
"""Checks the String Catalogs of the Mac and iPhone apps (apple/Resources/Localization): every key has a Korean
translation whose format specifiers match the key's, and, when given the folder of a build, every string the compiler
extracted from the Swift sources is in the catalog.

    scripts/check/localization.py                       the catalogs alone
    scripts/check/localization.py --build <derived-data> the catalogs against what a build extracted

A build extracts the strings of the SwiftUI views and of `String(localized:)` into one `.stringsdata` file per Swift file
(build settings SWIFT_EMIT_LOC_STRINGS and LOCALIZATION_PREFERS_STRING_CATALOGS, set in apple/project.yml). They are in
`<derived data>/Build/Intermediates.noindex/Basa.build/<configuration>/<target>.build/Objects-normal/<arch>/`. Build both
targets first (`xcodebuild ... -scheme BasaMac build`, and the same for BasaiOS on the simulator); the check reads every
`.stringsdata` under the folder. An entry the catalog marks `"shouldTranslate": false` (the text of the developer
harnesses, which a person never reads) needs no translation.

Exit status 0 when nothing is missing, 1 otherwise.
"""
import argparse
import glob
import json
import os
import re
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
CATALOGS = os.path.join(ROOT, "apple", "Resources", "Localization")
LANGUAGE = "ko"
SPECIFIER = re.compile(r"%(?:\d+\$)?(?:ll|l)?[d@fsux]")


def specifiers(text):
    """The format specifiers of `text` as a sorted list of their types, ignoring the position numbers."""
    return sorted(re.sub(r"\d+\$", "", match) for match in SPECIFIER.findall(text))


def values(localization):
    """Every string a localization holds: its own, or the ones of each plural/device variation."""
    if "stringUnit" in localization:
        yield localization["stringUnit"]
    for kind in localization.get("variations", {}).values():
        for variant in kind.values():
            yield from values(variant)


def check_catalog(name, problems):
    path = os.path.join(CATALOGS, name)
    with open(path, encoding="utf-8") as handle:
        catalog = json.load(handle)
    keys = set()
    for key, entry in catalog["strings"].items():
        keys.add(key)
        if entry.get("shouldTranslate") is False:
            continue
        localization = entry.get("localizations", {}).get(LANGUAGE)
        if not localization:
            problems.append(f"{name}: no {LANGUAGE} translation: {key!r}")
            continue
        units = list(values(localization))
        if not units or any(unit.get("state") != "translated" or not unit.get("value", "").strip() for unit in units):
            problems.append(f"{name}: empty or untranslated {LANGUAGE} text: {key!r}")
            continue
        english = entry.get("localizations", {}).get("en")
        reference = [unit["value"] for unit in values(english)] if english else [key]
        wanted = [specifiers(text) for text in reference]
        for unit in units:
            if specifiers(unit["value"]) not in wanted:
                problems.append(f"{name}: the format specifiers of {unit['value']!r} differ from {key!r}")
    return keys


def extracted(build):
    found = {}
    pattern = os.path.join(build, "**", "Objects-normal", "*", "*.stringsdata")
    for path in glob.glob(pattern, recursive=True):
        with open(path, encoding="utf-8") as handle:
            data = json.load(handle)
        for table, entries in data.get("tables", {}).items():
            for entry in entries:
                found.setdefault(table, {}).setdefault(entry["key"], os.path.basename(data["source"]))
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--build", help="a derived data folder holding a build of the apps")
    args = parser.parse_args()
    problems = []
    keys = {"Localizable": check_catalog("Localizable.xcstrings", problems), "InfoPlist": check_catalog("InfoPlist.xcstrings", problems)}
    if args.build:
        found = extracted(args.build)
        if not found:
            problems.append(f"no .stringsdata under {args.build}: build the apps first")
        for table, entries in found.items():
            for key, source in sorted(entries.items()):
                if key and key not in keys.get(table, set()):
                    problems.append(f"{table}: extracted from {source} but not in the catalog: {key!r}")
    for problem in problems:
        print(problem, file=sys.stderr)
    if problems:
        print(f"localization: {len(problems)} problem(s)", file=sys.stderr)
        return 1
    print(f"localization: every key of {', '.join(f'{t} ({len(k)})' for t, k in keys.items())} has a {LANGUAGE} translation")
    return 0


if __name__ == "__main__":
    sys.exit(main())
