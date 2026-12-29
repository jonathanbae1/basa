#!/usr/bin/env python3
"""Inspects a built Android APK (standard library plus SDK tools).

Checks the package identity, manifest, component exposure, backup policy, packaged files,
16 KB ELF/ZIP alignment, size caps and bundled licenses. Exits non-zero on any failure.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

# An APK holds the libraries of one of these.
ABIS = ("arm64-v8a", "x86_64")

ROOT = Path(__file__).resolve().parents[2]
ARGS = None


def fail(message):
    print(f"android-apk: {message}", file=sys.stderr)
    sys.exit(1)


def sdk_root():
    for key in ("ANDROID_HOME", "ANDROID_SDK_ROOT"):
        if os.environ.get(key):
            return Path(os.environ[key])
    default = Path.home() / "Library" / "Android" / "sdk"
    if default.is_dir():
        return default
    fail("ANDROID_HOME is not set and no default Android SDK was found")


def version_key(path):
    return tuple(int(part) if part.isdigit() else part for part in re.split(r"[.-]", path.name))


def sdk_tools():
    sdk = sdk_root()
    build_tools = sorted((sdk / "build-tools").iterdir(), key=version_key)
    if not build_tools:
        fail("no Android SDK Build Tools found")
    tools = build_tools[-1]
    aapt2 = tools / "aapt2"
    zipalign = tools / "zipalign"
    if not aapt2.is_file() or not zipalign.is_file():
        fail(f"aapt2 and zipalign are required from {tools}")
    ndk_root = sdk / "ndk"
    ndk_dirs = sorted(ndk_root.iterdir(), key=version_key) if ndk_root.is_dir() else []
    if not ndk_dirs:
        fail("no Android NDK found")
    prebuilt = sorted((ndk_dirs[-1] / "toolchains" / "llvm" / "prebuilt").iterdir())
    objdump = next((p / "bin" / "llvm-objdump" for p in prebuilt if (p / "bin" / "llvm-objdump").is_file()), None)
    if objdump is None:
        fail("llvm-objdump is missing from the Android NDK")
    return aapt2, zipalign, objdump


def run(args):
    proc = subprocess.run([str(a) for a in args], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    return proc.returncode, proc.stdout, proc.stderr


def parse_xmltree(apk, aapt2):
    code, out, err = run([aapt2, "dump", "xmltree", apk, "--file", "AndroidManifest.xml"])
    if code != 0:
        fail(f"aapt2 xmltree failed: {err.strip()}")
    root = {"tag": "", "attrs": {}, "children": [], "indent": -1}
    stack = [root]
    for line in out.splitlines():
        indent = len(line) - len(line.lstrip(" "))
        element = re.match(r"^\s*E: (\S+)", line)
        if element:
            while stack and stack[-1]["indent"] >= indent:
                stack.pop()
            node = {"tag": element.group(1), "attrs": {}, "children": [], "indent": indent}
            stack[-1]["children"].append(node)
            stack.append(node)
            continue
        attribute = re.match(r"^\s*A: (.+?)=(.*)$", line)
        if attribute and len(stack) > 1:
            raw_name = attribute.group(1)
            raw_name = re.sub(r"\(0x[0-9a-fA-F]+\)$", "", raw_name)
            raw_name = raw_name.replace("http://schemas.android.com/apk/res/android:", "")
            raw_value = attribute.group(2).strip()
            quoted = re.match(r'^"([^"]*)"', raw_value)
            if quoted:
                raw_value = quoted.group(1)
            else:
                raw_value = raw_value.split(" (Raw:", 1)[0]
            stack[-1]["attrs"][raw_name] = raw_value
    return root


def find(node, tag):
    if node["tag"] == tag:
        return node
    for child in node["children"]:
        found = find(child, tag)
        if found:
            return found
    return None


def badging(apk, aapt2):
    code, out, err = run([aapt2, "dump", "badging", apk])
    if code != 0:
        fail(f"aapt2 badging failed: {err.strip()}")
    info = {"labels": {}}
    package = re.search(r"^package: name='([^']*)'(?: versionCode='([^']*)')?(?: versionName='([^']*)')?", out, re.M)
    if package:
        info["package"] = package.group(1)
        info["version_code"] = package.group(2) or ""
        info["version_name"] = package.group(3) or ""
    for key, pattern in [
        ("min_sdk", r"^minSdkVersion:'([^']*)'"),
        ("target_sdk", r"^targetSdkVersion:'([^']*)'"),
        ("native_code", r"^native-code: (.*)"),
    ]:
        match = re.search(pattern, out, re.M)
        if match:
            info[key] = match.group(1)
    for match in re.finditer(r"^application-label(?:-([a-z-]+))?:'(.*)'$", out, re.M):
        info["labels"][match.group(1) or "en"] = match.group(2)
    info["debuggable"] = bool(re.search(r"^application-debuggable$", out, re.M))
    return info


def workspace_version():
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    in_package = False
    for raw in text.splitlines():
        line = raw.split("#", 1)[0].strip()
        if line.startswith("[") and line.endswith("]"):
            in_package = line == "[workspace.package]"
        elif in_package and line.startswith("version"):
            match = re.match(r'version\s*=\s*"([^"]+)"', line)
            if match:
                return match.group(1)
    fail("Cargo.toml has no [workspace.package] version")


def check_so(objdump, data, name):
    with tempfile.NamedTemporaryFile(suffix=".so") as handle:
        handle.write(data)
        handle.flush()
        code, out, err = run([objdump, "-p", handle.name])
    if code != 0:
        fail(f"llvm-objdump failed on {name}: {err.strip()}")
    loads = []
    for line in out.splitlines():
        load = re.match(r"^\s*LOAD\s+off\s+\S+\s+vaddr\s+\S+\s+paddr\s+\S+\s+align\s+2\*\*(\d+)", line)
        if load:
            loads.append({"align": int(load.group(1)), "filesz": None})
            continue
        if loads:
            filesz = re.search(r"\bfilesz\s+(0x[0-9a-fA-F]+)", line)
            if filesz:
                loads[-1]["filesz"] = int(filesz.group(1), 16)
    if not loads:
        fail(f"{name} has no ELF LOAD segments")
    for load in loads:
        if load["align"] < 14:
            fail(f"{name} has an ELF LOAD segment aligned to 2**{load['align']}, below 2**14 (16 KB)")
        if not load["filesz"]:
            fail(f"{name} has an ELF LOAD segment with no file image")


def main():
    parser = argparse.ArgumentParser(description="Check a built Basa Android APK")
    parser.add_argument("apk", nargs="?", default=str(ROOT / "android/app/build/outputs/apk/release/app-release-unsigned.apk"))
    parser.add_argument("--expected-id")
    parser.add_argument("--instrumentation-target")
    parser.add_argument("--instrumentation-runner")
    args = parser.parse_args()
    apk = Path(args.apk)
    if not apk.is_file():
        fail(f"APK not found: {apk}")
    aapt2, zipalign, objdump = sdk_tools()
    info = badging(apk, aapt2)
    manifest = parse_xmltree(apk, aapt2)
    root_node = manifest["children"][0] if manifest["children"] else manifest
    application = find(root_node, "application") or {"attrs": {}, "children": []}
    errors = []

    package = info.get("package", "")
    if args.expected_id and package != args.expected_id:
        errors.append(f"package is {package}, expected {args.expected_id}")
    if package not in {
        "dev.basa.android",
        "dev.basa.android.dev",
        "dev.basa.android.test",
        "dev.basa.android.test.collect",
        "dev.basa.android.test.benchmark",
        "dev.basa.android.test.runner",
    }:
        errors.append(f"unexpected package id: {package}")

    min_sdk = info.get("min_sdk")
    target_sdk = info.get("target_sdk")
    if min_sdk != "31" or target_sdk != "36":
        errors.append(f"SDK levels are min {min_sdk}, target {target_sdk}; expected 31/36")

    debuggable = application["attrs"].get("debuggable") == "true" or info["debuggable"]
    expect_debug = package in {"dev.basa.android.dev", "dev.basa.android.test", "dev.basa.android.test.runner"}
    if debuggable != expect_debug:
        errors.append(f"debuggable is {debuggable}; expected {expect_debug}")
    is_test_apk = package == "dev.basa.android.test.runner"
    if not is_test_apk:
        if application["attrs"].get("allowBackup") != "false":
            errors.append("allowBackup is not false")
        if "dataExtractionRules" not in application["attrs"]:
            errors.append("dataExtractionRules is missing")

    if package != "dev.basa.android.test.runner":
        expected_version = workspace_version()
        if info.get("version_name") != expected_version:
            errors.append(f"versionName is {info.get('version_name')}, expected {expected_version}")
        try:
            code = int(info.get("version_code", ""))
            if code < 2 or code > 2_100_000_000:
                errors.append(f"versionCode {code} is outside the monotonic published range")
        except ValueError:
            errors.append(f"versionCode is not an integer: {info.get('version_code', '')!r}")

    expected_labels = {
        "dev.basa.android": "Basa",
        "dev.basa.android.dev": "Basa",
        "dev.basa.android.test": "Basa Test",
        "dev.basa.android.test.collect": "Basa Profile",
        "dev.basa.android.test.benchmark": "Basa Benchmark",
    }
    if package in expected_labels and info["labels"].get("en") != expected_labels[package]:
        errors.append(f"English label is {info['labels'].get('en')!r}, expected {expected_labels[package]!r}")
    if package in {"dev.basa.android.test", "dev.basa.android.test.collect", "dev.basa.android.test.benchmark"}:
        korean = info["labels"].get("ko")
        if not korean:
            errors.append("Korean variant label is missing")

    instrumentation = find(root_node, "instrumentation")
    if package == "dev.basa.android.test.runner":
        if not instrumentation:
            errors.append("instrumentation element is missing from the test APK")
        else:
            target = instrumentation["attrs"].get("targetPackage")
            runner = instrumentation["attrs"].get("name")
            if target != "dev.basa.android.test":
                errors.append(f"instrumentation target is {target}, expected dev.basa.android.test")
            if runner != "dev.basa.android.IsolatedRunner":
                errors.append(f"instrumentation runner is {runner}, expected dev.basa.android.IsolatedRunner")
            if args.instrumentation_target and target != args.instrumentation_target:
                errors.append(f"instrumentation target {target} != {args.instrumentation_target}")
            if args.instrumentation_runner and runner != args.instrumentation_runner:
                errors.append(f"instrumentation runner {runner} != {args.instrumentation_runner}")
    elif instrumentation and not args.instrumentation_target:
        pass

    allowed_exported = {
        "dev.basa.android.app.MainActivity",
        "dev.basa.android.capture.ShareActivity",
        "dev.basa.android.capture.CaptureTile",
        "dev.basa.android.capture.CaptureWidget",
        "androidx.work.impl.background.systemjob.SystemJobService",
        "androidx.work.impl.diagnostics.DiagnosticsReceiver",
        "androidx.profileinstaller.ProfileInstallReceiver",
        "androidx.test.core.app.InstrumentationActivityInvoker$BootstrapActivity",
        "androidx.test.core.app.InstrumentationActivityInvoker$EmptyActivity",
        "androidx.test.core.app.InstrumentationActivityInvoker$EmptyFloatingActivity",
    }
    for node in application["children"]:
        if node["tag"] not in {"activity", "service", "receiver", "provider"}:
            continue
        name = node["attrs"].get("name", "")
        if node["attrs"].get("exported") == "true" and name not in allowed_exported:
            errors.append(f"unexpected exported component: {name}")
        if node["tag"] == "provider":
            authorities = node["attrs"].get("authorities", "")
            if authorities and not authorities.startswith(package):
                errors.append(f"provider {name} authority is outside the package: {authorities}")

    native_code = info.get("native_code", "")
    abi = native_code.strip("'")
    if not is_test_apk:
        if abi not in ABIS:
            errors.append(f"native-code is {native_code!r}; expected one of {ABIS}")

    # ZIP contents and license / test-fixture checks.
    with zipfile.ZipFile(apk) as archive:
        entries = archive.infolist()
        names = {item.filename for item in entries}
        libs = [item.filename for item in entries if item.filename.startswith("lib/")]
        if any(name.split("/")[1] != abi for name in libs):
            errors.append(f"APK contains native libraries for another ABI than {abi}")
        for required in (
            *(f"lib/{abi}/{lib}" for lib in ("libbasa_ffi.so", "libbasa_speech.so", "libjnidispatch.so")),
            "assets/editor/index.html",
            "assets/editor/basa_wasm.wasm",
            "assets/legal/NOTICE.txt",
        ):
            if not is_test_apk and required not in names:
                errors.append(f"missing required entry: {required}")
        if not is_test_apk and "assets/legal/NOTICE.txt" in names:
            notice = archive.read("assets/legal/NOTICE.txt").decode("utf-8", errors="replace")
            for required_text in ("ANDROID RUNTIME", "RUST CRATES", "EDITOR PACKAGES", "FONTS", "Apache-2.0", "MIT", "libffi"):
                if required_text not in notice:
                    errors.append(f"NOTICE.txt is missing {required_text}")
        test_assets = ROOT / "android/app/src/androidTest/assets"
        fixture_names = set()
        fixture_rel = set()
        if test_assets.is_dir():
            for path in test_assets.rglob("*"):
                if path.is_file():
                    fixture_names.add(path.name)
                    fixture_rel.add(path.relative_to(test_assets).as_posix())
        for name in names:
            if is_test_apk or not name.startswith("assets/"):
                continue
            relative = name[len("assets/"):]
            if relative in fixture_rel or Path(relative).name in fixture_names:
                errors.append(f"test fixture asset is packaged: {name}")
        for item in entries:
            if item.filename.endswith(".so"):
                check_so(objdump, archive.read(item.filename), item.filename)
        categories = {"library": [0, 0], "editor": [0, 0], "fonts": [0, 0], "dex": [0, 0], "other": [0, 0]}
        for item in entries:
            name = item.filename
            if name.startswith("lib/"):
                category = "library"
            elif name.endswith((".dex",)):
                category = "dex"
            elif name.startswith("assets/editor/"):
                category = "fonts" if name.endswith((".woff2", ".wwf2", ".ttf", ".otf")) else "editor"
            else:
                category = "other"
            categories[category][0] += item.compress_size
            categories[category][1] += item.file_size
        rust_size = archive.getinfo(f"lib/{abi}/libbasa_ffi.so").file_size if f"lib/{abi}/libbasa_ffi.so" in names else 0
        editor_raw = sum(item.file_size for item in entries if item.filename.startswith("assets/editor/"))
        if not is_test_apk and not any(item.filename.startswith("assets/editor/") for item in entries):
            errors.append("editor bundle is missing")
        budgets = json.loads((ROOT / "editor/size-budget.json").read_text(encoding="utf-8"))["limits"]
        release_like = package in {"dev.basa.android", "dev.basa.android.test.benchmark"}
        if release_like:
            if apk.stat().st_size > 48 * 1024 * 1024:
                errors.append(f"APK is {apk.stat().st_size} bytes, over 48 MiB")
            if rust_size > 24 * 1024 * 1024:
                errors.append(f"libbasa_ffi.so is {rust_size} bytes, over 24 MiB")
            if editor_raw > budgets["totalBytes"]:
                errors.append(f"editor bundle is {editor_raw} bytes, over totalBytes {budgets['totalBytes']}")
        if "assets/legal/NOTICE.txt" in names and any(
            name.startswith("assets/") and "NOTICE" in name for name in names if name != "assets/legal/NOTICE.txt"
        ):
            errors.append("duplicate notice asset found")
        print(f"APK {apk}: package={package} version={info.get('version_name', '')} ({info.get('version_code', '')}) "
              f"compressed={apk.stat().st_size / 1024 / 1024:.2f} MiB")
        for category, (compressed, uncompressed) in categories.items():
            print(f"  {category:<8} compressed={compressed / 1024 / 1024:.2f} MiB uncompressed={uncompressed / 1024 / 1024:.2f} MiB")
        print(f"  rust stripped={rust_size / 1024 / 1024:.2f} MiB editor raw={editor_raw / 1024 / 1024:.2f} MiB")

    code, out, err = run([zipalign, "-c", "-P", "16", "-v", "4", apk])
    if code != 0:
        errors.append(f"zipalign -c -P 16 failed:\n{(out + err).strip()}")

    if errors:
        for message in errors:
            print(f"FAIL: {message}", file=sys.stderr)
        sys.exit(1)
    print("android-apk: PASS")


if __name__ == "__main__":
    main()
