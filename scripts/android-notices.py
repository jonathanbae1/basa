#!/usr/bin/env python3
"""Builds android/generated/assets/legal/NOTICE.txt from the repository's actual inputs.

The output is deterministic: every component is listed with the version and license
expression it ships under, its copyright notices, once-each license texts, and the
root NOTICE. Missing license mappings, missing license texts and missing inputs fail
the build rather than shipping an incomplete notice.
"""
import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NOTICES = ROOT / "android" / "notices"
CARGO = ["cargo"]


def fail(message):
    print(f"android-notices: {message}", file=sys.stderr)
    sys.exit(1)


def norm(text):
    return re.sub(r"\s+", " ", text).strip().lower()


def run(args, cwd):
    proc = subprocess.run(args, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if proc.returncode != 0:
        fail(f"{' '.join(args)} failed:\n{proc.stderr.strip()}")
    return proc.stdout


def load_overrides():
    with open(NOTICES / "overrides.json", encoding="utf-8") as handle:
        data = json.load(handle)
    licenses = {}
    for name, relative in data["licenses"].items():
        path = NOTICES / relative
        if not path.is_file():
            fail(f"license text for {name} is missing at {path}")
        licenses[name] = path
    for name, extra in data["extraNotices"].items():
        path = NOTICES / extra["file"]
        if not path.is_file():
            fail(f"extra notice {name} is missing at {path}")
    extra_files = {name: NOTICES / extra["file"] for name, extra in data["extraNotices"].items()}
    return data, licenses, extra_files


def attribution_lines(text):
    lines = []
    for raw in text.splitlines():
        line = raw.strip().lstrip("*/# ").strip()
        if not line or len(line) > 240:
            continue
        low = line.lower()
        if "[yyyy]" in low or "[name of copyright owner]" in low:
            continue
        if not (
            re.match(r"^(?:portions\s+)?copyright\b", low)
            or line.startswith("©")
            or re.match(r"^\(c\)", low)
            or "copyright (c)" in low
            or "copyright ©" in low
        ):
            continue
        # A real attribution names a year, a copyright sign or (c); the word
        # "copyright" alone appears in the license conditions themselves.
        if not (re.search(r"\b(?:19|20)\d{2}\b", line) or "©" in line or "(c)" in low):
            continue
        if any(
            phrase in low
            for phrase in (
                "the above copyright",
                "copyright notice and this",
                "copyright notice appear",
                "copyright holder",
                "copyright owner",
                "copyright law",
                "copyright and related rights",
                "copyright license",
                "copyright interest",
                "copyright to ",
                "copyright of ",
                "copyright, patent",
                "copyright or other",
                "copyrightable",
                "copyrights",
                "exclusive copyright",
                "work made available under",
            )
        ):
            continue
        line = re.sub(r"\s+", " ", line)
        if line not in lines:
            lines.append(line)
    return lines


def without_attribution(text, attribution):
    drop = set(attribution)
    kept = []
    for raw in text.splitlines():
        cleaned = raw.strip().lstrip("*/# ").strip()
        if re.sub(r"\s+", " ", cleaned) in drop:
            continue
        kept.append(raw.rstrip())
    return "\n".join(kept).strip()


def license_ids(expression):
    expression = re.sub(r"\s+", " ", expression.replace("/", " OR ")).strip()
    ids = []
    for part in re.split(r"\s+(?:AND|OR)\s+", expression):
        part = part.strip().strip("()")
        if " WITH " in part:
            ids.append(part)
        else:
            for item in re.split(r"\s+OR\s+|\s+AND\s+|/", part):
                item = item.strip().strip("()")
                if item:
                    ids.append(item)
    return ids


def unique(values):
    seen = set()
    result = []
    for value in values:
        if value not in seen:
            seen.add(value)
            result.append(value)
    return result


class NoticeBuilder:
    def __init__(self, overrides, license_paths, extra_files):
        self.overrides = overrides
        self.license_paths = license_paths
        self.extra_files = extra_files
        self.license_texts = {}
        for name, path in license_paths.items():
            self.license_texts[name] = path.read_text(encoding="utf-8")
        self.license_norm = {name: norm(text) for name, text in self.license_texts.items()}
        self.components = {}
        self.extra_bodies = {}
        self.named_extras = {}

    def add_copyright(self, label, copyrights):
        if not copyrights:
            fail(f"no copyright notice found for {label}")
        return unique(copyrights)

    def add_component(self, section, name, version, expression, copyrights, note=None):
        label = f"{name} {version}" if version else name
        if expression != "RIDI Batang font license":
            for license_id in license_ids(expression):
                if license_id not in self.license_paths:
                    fail(f"no reviewed license mapping for {license_id!r} used by {label}")
        entry = self.components.setdefault(section, {})
        key = (name, version)
        if key in entry:
            return label
        entry[key] = {
            "name": name,
            "version": version,
            "license": expression,
            "copyrights": self.add_copyright(label, copyrights),
            "note": note,
        }
        return label

    def check_file(self, label, expression, texts):
        ids = license_ids(expression)
        combined = "\n".join(texts)
        combined_norm = norm(combined)
        hits = [license_id for license_id in ids if self.license_norm[license_id] in combined_norm]
        matched_length = sum(len(self.license_norm[i]) for i in set(hits))
        if not hits or len(combined_norm) > matched_length + 500:
            attribution = attribution_lines(combined)
            body = without_attribution(combined, attribution)
            if body:
                key = norm(body)
                if len(key) >= 200 and key not in self.license_norm.values():
                    self.extra_bodies.setdefault(key, {"body": body, "users": set()})["users"].add(label)
        return attribution_lines(combined)

    def add_extra_file(self, key, title):
        text = self.extra_files[key].read_text(encoding="utf-8").strip()
        body_key = norm(text)
        self.named_extras[body_key] = {"title": title, "body": text}

    def add_root_notices(self):
        for path in sorted(NOTICES.glob("*.txt")):
            text = path.read_text(encoding="utf-8").strip()
            if not text:
                fail(f"extra notice is empty: {path}")
            title = text.splitlines()[0].strip()
            self.named_extras.setdefault(norm(text), {"title": title, "body": text})

    def bundled(self):
        for item in self.overrides.get("bundledComponents", []):
            self.add_component(
                item["section"],
                item["name"],
                item.get("version"),
                item["license"],
                item["copyrights"],
                item.get("note"),
            )

    def cargo(self):
        metadata = json.loads(run(CARGO + ["metadata", "--locked", "--offline", "--format-version", "1"], ROOT))
        packages = {(p["name"], p["version"]): p for p in metadata["packages"]}
        crates = {}
        for target, package in [("aarch64-linux-android", "basa-ffi"), ("x86_64-linux-android", "basa-ffi"), ("wasm32-unknown-unknown", "basa-wasm")]:
            tree = run(
                CARGO
                + [
                    "tree",
                    "--color",
                    "never",
                    "--locked",
                    "--offline",
                    "--target",
                    target,
                    "-p",
                    package,
                    "--edges",
                    "normal",
                    "--prefix",
                    "none",
                    "--format",
                    "{p}|{l}",
                ],
                ROOT,
            )
            for line in tree.splitlines():
                line = line.strip().removesuffix(" (*)")
                if not line or "|" not in line:
                    continue
                package_part, expression = line.rsplit("|", 1)
                match = re.match(r"^(.+?) v(\S+)(?: .*)?$", package_part)
                if not match:
                    fail(f"cannot parse cargo tree line: {line}")
                name, version = match.group(1), match.group(2)
                info = packages.get((name, version))
                if info and Path(info["manifest_path"]).resolve().is_relative_to(ROOT):
                    continue
                crates.setdefault((name, version), set()).add(expression.strip())
        for (name, version), expressions in sorted(crates.items()):
            expression = " OR ".join(sorted(expressions))
            info = packages.get((name, version))
            if not info:
                fail(f"{name} {version} is in cargo tree but not cargo metadata")
            directory = Path(info["manifest_path"]).parent
            texts = self.license_texts_in(directory)
            label = f"{name} {version}"
            copyrights = attribution_lines("\n".join(texts))
            if name in self.overrides.get("cargoCopyrights", {}):
                copyrights = [self.overrides["cargoCopyrights"][name]]
            if not copyrights and info.get("authors"):
                copyrights = [f"Copyright {', '.join(info['authors'])}"]
            if not copyrights:
                fail(f"no copyright notice or authors found for Rust crate {label}")
            for text in texts:
                self.check_file(label, expression, [text])
            self.add_component("Rust crates (Android arm64 and WebAssembly)", name, version, expression, copyrights)

    @staticmethod
    def license_texts_in(directory):
        texts = []
        for path in sorted(directory.iterdir()):
            if not path.is_file():
                continue
            lower = path.name.lower()
            if lower.startswith(("license", "licence", "copying", "unlicense")):
                texts.append(path.read_text(encoding="utf-8", errors="replace"))
        for sub in (".licenses", "licenses"):
            nested = directory / sub
            if nested.is_dir():
                for path in sorted(nested.iterdir()):
                    if path.is_file() and path.name.lower().startswith(("license", "licence")):
                        texts.append(path.read_text(encoding="utf-8", errors="replace"))
        return texts

    def android(self, coordinates):
        if not coordinates:
            fail("no Android runtime artifacts were supplied; pass --android-artifact GROUP:NAME:VERSION")
        for coordinate in sorted(set(coordinates)):
            if coordinate.count(":") != 2:
                fail(f"bad Android artifact coordinate: {coordinate}")
            rule = None
            for candidate in self.overrides["androidGroups"]:
                prefix = candidate["prefix"]
                if (prefix.endswith((".", ":")) and coordinate.startswith(prefix)) or (
                    not prefix.endswith((".", ":")) and (coordinate == prefix or coordinate.startswith(prefix + ":"))
                ):
                    rule = candidate
                    break
            if not rule:
                fail(f"no reviewed license mapping for Android artifact {coordinate}")
            if rule["license"] not in self.license_paths:
                fail(f"no license text for Android artifact {coordinate}: {rule['license']}")
            group_name, version = coordinate.rsplit(":", 1)
            # Keep the group in the component name so same-named artifacts stay distinct.
            self.add_component(
                "Android runtime",
                group_name,
                version,
                rule["license"],
                [rule["copyright"]],
                rule.get("note"),
            )
            for extra in rule.get("extras", []):
                if extra not in self.extra_files:
                    fail(f"Android artifact {coordinate} references missing extra notice {extra}")
                self.add_extra_file(extra, self.overrides["extraNotices"][extra]["title"])

    def editor(self):
        lock_path = ROOT / "editor" / "package-lock.json"
        if not lock_path.is_file():
            fail("editor/package-lock.json is missing")
        lock = json.loads(lock_path.read_text(encoding="utf-8"))
        packages = lock.get("packages", {})
        root_package = packages.get("", {})

        def resolve(from_key, name):
            base = from_key
            while True:
                candidate = (base + "/node_modules/" if base else "node_modules/") + name
                if candidate in packages:
                    return candidate
                if not base:
                    return None
                index = base.rfind("/node_modules/")
                base = base[:index] if index >= 0 else ""

        selected = set()

        def add(from_key, name):
            key = resolve(from_key, name)
            if not key:
                fail(f"editor package-lock.json cannot resolve {name} from {from_key or 'the root'}")
            if key in selected:
                return
            selected.add(key)
            for dependency in packages[key].get("dependencies", {}):
                add(key, dependency)

        for dependency in root_package.get("dependencies", {}):
            add("", dependency)
        for key in sorted(selected):
            info = packages[key]
            path = ROOT / "editor" / key
            if not path.is_dir():
                fail(f"editor package {key} is not installed; run npm ci in editor/ first")
            texts = []
            for entry in sorted(path.iterdir()):
                if entry.is_file() and entry.name.lower().startswith(("license", "licence", "copying")):
                    texts.append(entry.read_text(encoding="utf-8", errors="replace"))
            if not texts:
                fail(f"editor package {key} has no license file")
            expression = info.get("license")
            if not expression:
                package_json = path / "package.json"
                if package_json.is_file():
                    expression = json.loads(package_json.read_text(encoding="utf-8")).get("license")
            if not expression:
                fail(f"editor package {key} has no license field")
            copyrights = attribution_lines("\n".join(texts))
            if not copyrights:
                package_json = path / "package.json"
                if package_json.is_file():
                    author = json.loads(package_json.read_text(encoding="utf-8")).get("author")
                    if isinstance(author, str) and author:
                        copyrights = [f"Copyright {author}"]
                    elif isinstance(author, dict) and author.get("name"):
                        copyrights = [f"Copyright {author['name']}"]
            if not copyrights:
                fail(f"no copyright notice found for editor package {key}")
            name = key.split("node_modules/")[-1]
            label = f"{name} {info.get('version', '')}".strip()
            for text in texts:
                self.check_file(label, expression, [text])
            self.add_component("Editor packages", name, info.get("version"), expression, copyrights)

        font_names = {
            "D2Coding.txt": "D2Coding",
            "Libron-OFL.txt": "Libron",
            "NotoSansKR.txt": "Noto Sans KR",
            "Pretendard.txt": "Pretendard",
            "RIDIBatang.txt": "RIDI Batang",
            "inter.txt": "Inter",
            "jetbrains-mono.txt": "JetBrains Mono",
        }
        license_dir = ROOT / "editor" / "public" / "licenses"
        if not license_dir.is_dir():
            fail("editor/public/licenses is missing")
        known_fonts = sorted(license_dir.iterdir())
        if {p.name for p in known_fonts} != set(font_names):
            fail("editor/public/licenses files changed without updating the font list in android-notices.py")
        for path in known_fonts:
            text = path.read_text(encoding="utf-8", errors="replace")
            copyrights = attribution_lines(text)
            if path.name == "RIDIBatang.txt":
                expression = "RIDI Batang font license"
                self.add_extra_file("ridi-batang", self.overrides["extraNotices"]["ridi-batang"]["title"])
            else:
                expression = "OFL-1.1"
                self.check_file(font_names[path.name], expression, [text])
            self.add_component("Fonts", font_names[path.name], None, expression, copyrights)

    def render(self):
        root_notice = (ROOT / "NOTICE").read_text(encoding="utf-8").strip()
        root_license = (ROOT / "LICENSE").read_text(encoding="utf-8").strip()
        self.license_texts["Apache-2.0"] = root_license
        self.license_norm["Apache-2.0"] = norm(root_license)
        notice_norm = norm(root_notice)
        used_licenses = set()
        for section in self.components.values():
            for component in section.values():
                ids = license_ids(component["license"])
                if component["license"] == "RIDI Batang font license":
                    continue
                used_licenses.update(ids)
        for component in self.components.get("Android runtime", {}).values():
            used_licenses.update(license_ids(component["license"]))
        for license_id in sorted(used_licenses):
            if license_id not in self.license_texts:
                fail(f"no license text for {license_id!r}")
            if not self.license_norm[license_id]:
                fail(f"license text for {license_id!r} is empty")

        lines = [
            "Basa for Android",
            "Third-party software, fonts and license notices",
            "",
            "Basa is licensed under the Apache License, Version 2.0 (the root LICENSE).",
            "The Android app is distributed under GPL-3.0-or-later because it includes TinyASR;",
            "its source code is at https://github.com/jonathanbae1/basa.",
            "This file lists every bundled component, its version and copyright notices, and",
            "reproduces the license texts and notices that apply. All texts are read from the",
            "repository and locked dependencies at build time.",
            "",
        ]
        section_order = ["Android runtime", "Bundled speech engine (Android)", "Rust crates (Android arm64 and WebAssembly)", "Editor packages", "Fonts"]
        for section in section_order:
            entries = self.components.get(section, {})
            if not entries:
                continue
            lines.append("=" * 80)
            lines.append(section.upper())
            lines.append("=" * 80)
            lines.append("")
            for key in sorted(entries):
                component = entries[key]
                version = f" {component['version']}" if component["version"] else ""
                lines.append(f"- {component['name']}{version} — {component['license']}")
                if component.get("note"):
                    lines.append(f"  {component['note']}")
                for copyright_line in component["copyrights"]:
                    lines.append(f"  {copyright_line}")
            lines.append("")

        lines.append("=" * 80)
        lines.append("BASA NOTICE")
        lines.append("=" * 80)
        lines.append("")
        lines.append(root_notice)
        lines.append("")

        lines.append("=" * 80)
        lines.append("LICENSE TEXTS")
        lines.append("=" * 80)
        lines.append("")
        printed_bodies = {}
        for license_id in sorted(used_licenses):
            text = self.license_texts[license_id].strip()
            body_key = norm(text)
            if body_key in printed_bodies:
                lines.append(f"--- {license_id} ---")
                lines.append(f"Same text as {printed_bodies[body_key]}.")
                lines.append("")
                continue
            printed_bodies[body_key] = license_id
            lines.append(f"--- {license_id} ---")
            if body_key and body_key in notice_norm:
                lines.append("The full text is reproduced in the Basa NOTICE above.")
            else:
                lines.append(text)
            lines.append("")

        extra_items = []
        for key, item in self.named_extras.items():
            extra_items.append((item["title"], item["body"], item["title"]))
        for key, item in self.extra_bodies.items():
            users = ", ".join(sorted(item["users"]))
            extra_items.append((users, item["body"], None))
        extra_items.sort(key=lambda item: (item[0], item[1]))
        printed_extra = set()
        if extra_items:
            lines.append("=" * 80)
            lines.append("ADDITIONAL NOTICES AND LICENSE TEXTS")
            lines.append("=" * 80)
            lines.append("")
            for label, body, title in extra_items:
                body_key = norm(body)
                if not body_key or body_key in printed_extra:
                    continue
                if body_key in notice_norm:
                    continue
                printed_extra.add(body_key)
                lines.append("-" * 80)
                lines.append(title if title else f"Additional license text for: {label}")
                lines.append("-" * 80)
                lines.append("")
                lines.append(body.strip())
                lines.append("")
        return "\n".join(lines).rstrip() + "\n"


def main():
    parser = argparse.ArgumentParser(description="Generate the Android bundled NOTICE.txt")
    parser.add_argument("--output", default=str(ROOT / "android" / "generated" / "assets" / "legal" / "NOTICE.txt"))
    parser.add_argument("--android-artifact", action="append", default=[])
    args = parser.parse_args()

    overrides, license_paths, extra_files = load_overrides()
    builder = NoticeBuilder(overrides, license_paths, extra_files)
    builder.add_root_notices()
    builder.android(args.android_artifact)
    builder.cargo()
    builder.editor()
    builder.bundled()
    output = Path(args.output)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(builder.render(), encoding="utf-8")
    print(f"{output}: {output.stat().st_size} bytes")


if __name__ == "__main__":
    main()
