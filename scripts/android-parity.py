#!/usr/bin/env python3
"""Drives the isolated Android parity journeys on disposable emulators and records artifacts.

Standard library only. Every adb call names its serial explicitly; the script refuses physical devices for the
AVD matrix, wrong packages, wrong instrumentation targets, redirects and mismatched installed APKs.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import pathlib
import re
import secrets
import shutil
import struct
import subprocess
import sys
import time
import zipfile
import zlib

TARGET = "dev.basa.android.test"
RUNNER_PACKAGE = "dev.basa.android.test.runner"
RUNNER_CLASS = "dev.basa.android.IsolatedRunner"
INSTRUMENTATION = f"{RUNNER_PACKAGE}/{RUNNER_CLASS}"
PARITY_CLASS = "dev.basa.android.ParityTest"
TYPING_CLASS = "dev.basa.android.KoreanTypingTest"
DAILY_CLASS = "dev.basa.android.DailyUseTest"
ROWS = ["editor", "home", "library", "inbox", "tasks", "calendar", "sync", "capture", "assistant", "meetings"]
PRESETS = ["light", "dark", "ko", "font200", "ko-font200-320", "fold", "tablet"]
SMALL_TEXT_PRESETS = ["editor", "home", "calendar"]
SEGMENT = re.compile(r"^[A-Za-z0-9._-]{1,64}$")
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"


class CheckError(Exception):
    pass


def repo_root() -> pathlib.Path:
    return pathlib.Path(__file__).resolve().parent.parent


def sdk_root() -> pathlib.Path:
    for name in ("ANDROID_HOME", "ANDROID_SDK_ROOT"):
        value = os.environ.get(name)
        if value and pathlib.Path(value).is_dir():
            return pathlib.Path(value)
    for candidate in (pathlib.Path.home() / "Library/Android/sdk", pathlib.Path.home() / "Android/Sdk"):
        if candidate.is_dir():
            return candidate
    raise CheckError("Android SDK not found; set ANDROID_HOME")


def adb_path() -> str:
    explicit = os.environ.get("ADB")
    if explicit and os.path.isfile(explicit):
        return explicit
    probe = sdk_root() / "platform-tools" / "adb"
    if probe.is_file():
        return str(probe)
    found = shutil.which("adb")
    if found:
        return found
    raise CheckError("adb not found; set ANDROID_HOME or ADB")


def aapt2_path() -> str:
    explicit = os.environ.get("AAPT2")
    if explicit and os.path.isfile(explicit):
        return explicit
    build_tools = sdk_root() / "build-tools"
    if build_tools.is_dir():
        versions = []
        for directory in build_tools.iterdir():
            if directory.is_dir():
                probe = directory / "aapt2"
                if probe.is_file():
                    parts = tuple(int(part) if part.isdigit() else 0 for part in directory.name.split("."))
                    versions.append((parts, probe))
        if versions:
            versions.sort()
            return str(versions[-1][1])
    raise CheckError("aapt2 not found; set AAPT2 or install Android Build Tools")


def run(cmd: list[str], *, timeout: int = 120, check: bool = True) -> subprocess.CompletedProcess[str]:
    try:
        result = subprocess.run(cmd, text=True, capture_output=True, timeout=timeout)
    except subprocess.TimeoutExpired as error:
        raise CheckError(f"timed out after {timeout}s: {' '.join(cmd)}") from error
    if check and result.returncode != 0:
        tail = (result.stderr or result.stdout or "").strip().splitlines()[-8:]
        raise CheckError(f"command failed ({result.returncode}): {' '.join(cmd)}\n" + "\n".join(tail))
    return result


def run_bytes(cmd: list[str], *, timeout: int = 120, check: bool = True) -> bytes:
    try:
        result = subprocess.run(cmd, capture_output=True, timeout=timeout)
    except subprocess.TimeoutExpired as error:
        raise CheckError(f"timed out after {timeout}s: {' '.join(cmd)}") from error
    if check and result.returncode != 0:
        tail = result.stderr.decode("utf-8", "replace").strip().splitlines()[-8:]
        raise CheckError(f"command failed ({result.returncode}): {' '.join(cmd)}\n" + "\n".join(tail))
    return result.stdout


def adb(serial: str, args: list[str], *, timeout: int = 60, check: bool = True) -> subprocess.CompletedProcess[str]:
    if not serial:
        raise CheckError("Refusing an adb command without an explicit serial")
    return run([adb_path(), "-s", serial, *args], timeout=timeout, check=check)


def adb_bytes(serial: str, args: list[str], *, timeout: int = 120) -> bytes:
    if not serial:
        raise CheckError("Refusing an adb command without an explicit serial")
    return run_bytes([adb_path(), "-s", serial, *args], timeout=timeout)


def shell(serial: str, *args: str, timeout: int = 60, check: bool = True) -> subprocess.CompletedProcess[str]:
    return adb(serial, ["shell", *args], timeout=timeout, check=check)


def sha256_file(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


# ---- APK manifests and inspection ----

def parse_xmltree(text: str) -> list[dict]:
    roots: list[dict] = []
    stack: list[tuple[int, dict]] = []
    for raw in text.splitlines():
        if not raw.strip() or raw.lstrip().startswith("N:"):
            continue
        indent = len(raw) - len(raw.lstrip(" "))
        line = raw.strip()
        if line.startswith("E: "):
            tag = line[3:].split(" ", 1)[0]
            node = {"tag": tag, "attrs": {}, "children": []}
            while stack and stack[-1][0] >= indent:
                stack.pop()
            if stack:
                stack[-1][1]["children"].append(node)
            else:
                roots.append(node)
            stack.append((indent, node))
        elif line.startswith("A: ") and stack:
            attr = line[3:]
            match = re.match(r"^(?:[^=]+:)?([A-Za-z0-9_]+)(?:\(0x[0-9A-Fa-f]+\))?=(.*)$", attr)
            if not match:
                continue
            key, rhs = match.group(1), match.group(2)
            if rhs.startswith('"'):
                quoted = re.match(r'^"((?:[^"\\]|\\.)*)"', rhs)
                value = quoted.group(1) if quoted else rhs
            else:
                value = rhs.split(" (Raw:", 1)[0].strip()
            stack[-1][1]["attrs"][key] = value
    return roots


def manifest_of(apk: pathlib.Path) -> dict:
    if not apk.is_file():
        raise CheckError(f"APK not found: {apk}")
    if not zipfile.is_zipfile(apk):
        raise CheckError(f"Not an APK archive: {apk}")
    text = run([aapt2_path(), "dump", "xmltree", "--file", "AndroidManifest.xml", str(apk)]).stdout
    roots = parse_xmltree(text)
    manifest = next((node for node in roots if node["tag"] == "manifest"), None)
    if manifest is None:
        raise CheckError(f"No manifest element in {apk}")
    uses_sdk = next((node for node in manifest["children"] if node["tag"] == "uses-sdk"), None)
    application = next((node for node in manifest["children"] if node["tag"] == "application"), None)
    instruments = [node["attrs"] for node in manifest["children"] if node["tag"] == "instrumentation"]
    with zipfile.ZipFile(apk) as archive:
        entries = archive.namelist()
    libs = sorted({entry.split("/")[1] for entry in entries if entry.startswith("lib/") and len(entry.split("/")) >= 3})
    return {
        "path": str(apk),
        "package": manifest["attrs"].get("package"),
        "version_code": _int_or_none(manifest["attrs"].get("versionCode")),
        "version_name": manifest["attrs"].get("versionName"),
        "min_sdk": _int_or_none(uses_sdk["attrs"].get("minSdkVersion")) if uses_sdk else None,
        "target_sdk": _int_or_none(uses_sdk["attrs"].get("targetSdkVersion")) if uses_sdk else None,
        "application": application["attrs"] if application else {},
        "debuggable": (application or {}).get("attrs", {}).get("debuggable") == "true",
        "instrumentation": instruments,
        "libs": libs,
        "entries": set(entries),
        "sha256": sha256_file(apk),
    }


def _int_or_none(value: str | None) -> int | None:
    try:
        return int(value) if value not in (None, "") else None
    except ValueError:
        return None


def inspect_isolated_apks(apk: pathlib.Path, test_apk: pathlib.Path) -> dict:
    target = manifest_of(apk)
    test = manifest_of(test_apk)
    problems: list[str] = []
    if target["package"] != TARGET:
        problems.append(f"target APK package is {target['package']!r}, expected {TARGET!r}")
    if not target["version_name"] or target["version_code"] is None:
        problems.append("target APK has no versionName/versionCode")
    if target["libs"] != ["arm64-v8a"] or "lib/arm64-v8a/libbasa_ffi.so" not in target["entries"]:
        problems.append(f"target APK is not arm64-only with libbasa_ffi.so (libs={target['libs']})")
    if not target["debuggable"]:
        problems.append("target APK must be the debuggable isolated build for run-as screenshot pulls")
    if target["instrumentation"]:
        problems.append("target APK must not declare instrumentation")
    if test["package"] != RUNNER_PACKAGE:
        problems.append(f"test APK package is {test['package']!r}, expected {RUNNER_PACKAGE!r}")
    if test["libs"] and test["libs"] != ["arm64-v8a"]:
        problems.append(f"test APK carries unexpected ABIs: {test['libs']}")
    matching = [
        item for item in test["instrumentation"]
        if item.get("targetPackage") == TARGET and item.get("name") == RUNNER_CLASS
    ]
    if len(matching) != 1 or len(test["instrumentation"]) != 1:
        problems.append(
            f"test APK must declare exactly one instrumentation {RUNNER_CLASS} -> {TARGET}; got {test['instrumentation']}",
        )
    if test["min_sdk"] is not None and target["min_sdk"] is not None and test["min_sdk"] > target["min_sdk"]:
        problems.append("test APK minSdk is higher than the target's")
    if problems:
        raise CheckError("APK inspection failed:\n  - " + "\n  - ".join(problems))
    return {"target": target, "test": test}


def default_parity_apks() -> tuple[pathlib.Path, pathlib.Path]:
    root = repo_root() / "android/app/build/outputs/apk"
    target_candidates = sorted((root / "isolated").glob("*.apk")) if (root / "isolated").is_dir() else []
    test_candidates = sorted((root / "androidTest/isolated").glob("*.apk")) if (root / "androidTest/isolated").is_dir() else []
    if len(target_candidates) != 1 or len(test_candidates) != 1:
        raise CheckError(
            "Cannot pick the isolated APKs; pass --apk and --test-apk. "
            f"Found target={target_candidates}, test={test_candidates}",
        )
    return target_candidates[0], test_candidates[0]


# ---- device validation ----

def prop(serial: str, name: str) -> str:
    return shell(serial, "getprop", name).stdout.strip()


def avd_name(serial: str) -> str:
    result = adb(serial, ["emu", "avd", "name"], check=False)
    output = (result.stdout or "").strip().splitlines()
    if result.returncode != 0 or not output:
        raise CheckError(f"{serial}: could not read the emulator AVD name: {(result.stderr or result.stdout).strip()}")
    name = output[0].strip()
    if not name or name.startswith("KO:"):
        raise CheckError(f"{serial}: emulator console refused the AVD name: {name}")
    return name


def wm_size(serial: str) -> tuple[int, int, bool]:
    text = shell(serial, "wm", "size").stdout
    override = re.search(r"Override size:\s*(\d+)x(\d+)", text)
    if override:
        return int(override.group(1)), int(override.group(2)), True
    physical = re.search(r"Physical size:\s*(\d+)x(\d+)", text)
    if physical:
        return int(physical.group(1)), int(physical.group(2)), False
    raise CheckError(f"{serial}: could not read wm size: {text.strip()}")


def wm_density(serial: str) -> tuple[int, bool]:
    text = shell(serial, "wm", "density").stdout
    override = re.search(r"Override density:\s*(\d+)", text)
    if override:
        return int(override.group(1)), True
    physical = re.search(r"Physical density:\s*(\d+)", text)
    if physical:
        return int(physical.group(1)), False
    raise CheckError(f"{serial}: could not read wm density: {text.strip()}")


def dp_bounds(serial: str) -> dict:
    width, height, size_override = wm_size(serial)
    density, density_override = wm_density(serial)
    smallest_px = min(width, height)
    return {
        "width_px": width,
        "height_px": height,
        "density": density,
        "size_override": size_override,
        "density_override": density_override,
        "width_dp": round(width * 160 / density, 1),
        "height_dp": round(height * 160 / density, 1),
        "smallest_width_dp": round(smallest_px * 160 / density, 1),
    }


def screen_unlocked(serial: str) -> bool:
    power = shell(serial, "dumpsys", "power", check=False).stdout
    if "mWakefulness=Awake" not in power:
        return False
    policy = shell(serial, "dumpsys", "window", "policy", check=False).stdout
    if "interactiveState=INTERACTIVE_STATE_AWAKE" in policy and "screenState=SCREEN_STATE_ON" not in policy:
        return False
    windows = shell(serial, "dumpsys", "window", check=False).stdout
    if re.search(r"(mShowingLockscreen|mDreamingLockscreen|isStatusBarKeyguard)=true", windows):
        return False
    if re.search(r"mCurrentFocus=Window\{[^}]*(Keyguard|NotificationShade)", windows):
        return False
    return True


def personal_accounts(serial: str) -> list[str]:
    text = shell(serial, "dumpsys", "account", check=False).stdout
    return re.findall(r"Account\s*\{\s*name=([^,}\s]+)", text)


def validate_avd(serial: str, role: str, expected_name: str | None = None) -> dict:
    if not re.fullmatch(r"emulator-\d+", serial):
        raise CheckError(f"{serial}: only explicit emulator serials are accepted for the AVD matrix")
    state = adb(serial, ["get-state"], timeout=15).stdout.strip()
    if state != "device":
        raise CheckError(f"{serial}: device is not ready ({state!r})")
    if prop(serial, "ro.kernel.qemu") != "1":
        raise CheckError(f"{serial}: ro.kernel.qemu is not 1; refusing a physical device")
    abi = prop(serial, "ro.product.cpu.abi")
    if abi != "arm64-v8a":
        raise CheckError(f"{serial}: CPU ABI is {abi!r}, expected arm64-v8a")
    api = _int_or_none(prop(serial, "ro.build.version.sdk"))
    if api is None or api < 31:
        raise CheckError(f"{serial}: API level {api} is below 31")
    name = avd_name(serial)
    boot_name = prop(serial, "ro.boot.qemu.avd_name")
    if boot_name and boot_name != name:
        raise CheckError(f"{serial}: AVD name {name!r} disagrees with ro.boot.qemu.avd_name {boot_name!r}")
    emulator = sdk_root() / "emulator" / "emulator"
    if not boot_name and emulator.is_file():
        listed = run([str(emulator), "-list-avds"], check=False).stdout.splitlines()
        if name not in [line.strip() for line in listed if line.strip()]:
            raise CheckError(f"{serial}: AVD name {name!r} is not one of the local AVDs")
    if expected_name and name != expected_name:
        raise CheckError(f"{serial}: AVD is {name!r}, expected {expected_name!r}")
    if not screen_unlocked(serial):
        raise CheckError(f"{serial}: the emulator is locked or asleep; unlock it before running")
    accounts = personal_accounts(serial)
    if accounts:
        raise CheckError(f"{serial}: refusing a device with personal accounts ({', '.join(accounts[:3])})")
    bounds = dp_bounds(serial)
    if role == "tablet" and bounds["smallest_width_dp"] < 840:
        raise CheckError(
            f"{serial}: tablet AVD is {bounds['smallest_width_dp']}dp wide (smallest), expected at least 840dp",
        )
    info = {
        "serial": serial,
        "role": role,
        "avd_name": name,
        "abi": abi,
        "api": api,
        "bounds": bounds,
    }
    return info


def device_snapshot(serial: str) -> dict:
    bounds = dp_bounds(serial)
    webview_raw = shell(serial, "dumpsys", "webviewupdate", check=False).stdout
    webview = re.search(r"Current WebView package \(name, version\):\s*\(([^,]+),\s*([^)]+)\)", webview_raw)
    if not webview:
        webview = re.search(r"Current WebView package.*?:\s*\(([^,]+),\s*([^)]+)\)", webview_raw)
    locale_raw = shell(serial, "settings", "get", "system", "system_locales", check=False).stdout.strip()
    if not locale_raw or locale_raw == "null":
        locale_raw = prop(serial, "persist.sys.locale") or prop(serial, "ro.product.locale")
    night_raw = shell(serial, "cmd", "uimode", "night", check=False).stdout.strip()
    night = re.search(r"Night mode:\s*(\S+)", night_raw)
    font_raw = shell(serial, "settings", "get", "system", "font_scale", check=False).stdout.strip()
    page_raw = shell(serial, "getconf", "PAGE_SIZE", check=False).stdout.strip()
    page_size = _int_or_none(page_raw)
    if page_size is None:
        page_size = _int_or_none(prop(serial, "ro.product.page_size"))
    return {
        "sdk": _int_or_none(prop(serial, "ro.build.version.sdk")),
        "release": prop(serial, "ro.build.version.release"),
        "sdk_codename": prop(serial, "ro.build.version.codename"),
        "abi": prop(serial, "ro.product.cpu.abi"),
        "avd_name": prop(serial, "ro.boot.qemu.avd_name") or None,
        "webview_package": webview.group(1).strip() if webview else None,
        "webview_version": webview.group(2).strip() if webview else None,
        "locale": locale_raw or None,
        "theme": night.group(1) if night else None,
        "theme_raw": night_raw or None,
        "font_scale": _float_or_none(font_raw) or (1.0 if font_raw in ("null", "") else None),
        "font_scale_raw": font_raw or None,
        "page_size": page_size,
        "bounds": bounds,
        "display_size_override": bounds["size_override"],
        "display_density_override": bounds["density_override"],
        "wm_size": f"{bounds['width_px']}x{bounds['height_px']}",
    }


def _float_or_none(value: str | None) -> float | None:
    try:
        return float(value) if value not in (None, "", "null") else None
    except ValueError:
        return None


# ---- package installation and verification ----

def remote_apk_path(serial: str, package: str) -> str:
    output = shell(serial, "pm", "path", package).stdout.strip()
    lines = [line.strip() for line in output.splitlines() if line.strip().startswith("package:")]
    if len(lines) != 1:
        raise CheckError(f"{serial}: {package} is not installed exactly once: {output!r}")
    path = lines[0].split(":", 1)[1]
    if not path.startswith("/data/"):
        raise CheckError(f"{serial}: {package} is installed at an unexpected path: {path}")
    return path


def installed_info(serial: str, package: str) -> dict:
    dump = shell(serial, "dumpsys", "package", package).stdout
    container = dump.split(f"Package [{package}]", 1)
    if len(container) != 2:
        raise CheckError(f"{serial}: dumpsys package has no entry for {package}")
    section = container[1]
    version_name = re.search(r"versionName=(\S+)", section)
    version_code = re.search(r"versionCode=(\d+)", section)
    path = remote_apk_path(serial, package)
    digest_out = shell(serial, "sha256sum", path).stdout.strip().split()
    if not digest_out or not re.fullmatch(r"[0-9a-f]{64}", digest_out[0]):
        raise CheckError(f"{serial}: could not read the installed digest of {package}")
    return {
        "package": package,
        "path": path,
        "version_name": version_name.group(1) if version_name else None,
        "version_code": int(version_code.group(1)) if version_code else None,
        "sha256": digest_out[0],
    }


def verify_instrumentation(serial: str) -> str:
    output = shell(serial, "pm", "list", "instrumentation").stdout
    expected = f"instrumentation:{RUNNER_CLASS}/{RUNNER_PACKAGE} (target={TARGET})"
    lines = [line.strip() for line in output.splitlines() if line.strip()]
    if expected not in lines:
        raise CheckError(f"{serial}: instrumentation {expected!r} is not installed; found {lines}")
    for line in lines:
        if f"target={TARGET} " in line + " " and line != expected:
            raise CheckError(f"{serial}: an unexpected instrumentation targets {TARGET}: {line}")
    return expected


def install_and_verify(serial: str, inspected: dict) -> dict:
    target = inspected["target"]
    test = inspected["test"]
    for apk in (pathlib.Path(target["path"]), pathlib.Path(test["path"])):
        result = adb(serial, ["install", "-r", "-t", str(apk)], timeout=300, check=False)
        if result.returncode != 0 or "Success" not in (result.stdout + result.stderr):
            raise CheckError(f"{serial}: install failed for {apk.name}: {(result.stdout + result.stderr).strip()}")
    installed_target = installed_info(serial, TARGET)
    installed_test = installed_info(serial, RUNNER_PACKAGE)
    problems = []
    if installed_target["version_name"] != target["version_name"]:
        problems.append(f"installed versionName {installed_target['version_name']} != APK {target['version_name']}")
    if installed_target["version_code"] != target["version_code"]:
        problems.append(f"installed versionCode {installed_target['version_code']} != APK {target['version_code']}")
    if installed_target["sha256"] != target["sha256"]:
        problems.append("installed target APK digest differs from the inspected APK")
    if installed_test["sha256"] != test["sha256"]:
        problems.append("installed test APK digest differs from the inspected APK")
    if installed_target["path"] == installed_test["path"]:
        problems.append("target and test packages resolved to the same APK")
    if problems:
        raise CheckError(f"{serial}: installed verification failed:\n  - " + "\n  - ".join(problems))
    instrumentation = verify_instrumentation(serial)
    return {
        "serial": serial,
        "target": installed_target,
        "test": installed_test,
        "instrumentation": instrumentation,
    }


# ---- instrumentation result parsing ----

def parse_instrumentation(text: str) -> dict:
    statuses: list[dict] = []
    result_bundle: dict[str, str] = {}
    current: dict[str, str] | None = None
    open_key: str | None = None
    mode: str | None = None
    final_code: int | None = None
    failed_lines: list[str] = []
    raw_errors: list[str] = []

    def flush_multiline():
        nonlocal open_key
        open_key = None

    for raw in text.splitlines():
        if raw.startswith("INSTRUMENTATION_STATUS: "):
            flush_multiline()
            if mode != "status" or current is None:
                if current is not None:
                    statuses.append({"code": 0, **current})
                current = {}
                mode = "status"
            key, _, value = raw[len("INSTRUMENTATION_STATUS: "):].partition("=")
            key = key.strip()
            current[key] = value
            if key in ("stream", "stack"):
                open_key = key
        elif raw.startswith("INSTRUMENTATION_STATUS_CODE: "):
            flush_multiline()
            if current is not None:
                code = _int_or_none(raw[len("INSTRUMENTATION_STATUS_CODE: "):].strip())
                statuses.append({"code": code if code is not None else -99, **current})
                current = None
            mode = None
        elif raw.startswith("INSTRUMENTATION_RESULT: "):
            flush_multiline()
            mode = "result"
            key, _, value = raw[len("INSTRUMENTATION_RESULT: "):].partition("=")
            key = key.strip()
            result_bundle[key] = value
            if key in ("stream", "stack"):
                open_key = key
        elif raw.startswith("INSTRUMENTATION_CODE: "):
            flush_multiline()
            final_code = _int_or_none(raw[len("INSTRUMENTATION_CODE: "):].strip())
            mode = None
        elif raw.startswith(("INSTRUMENTATION_FAILED:", "INSTRUMENTATION_ABORTED:")):
            flush_multiline()
            failed_lines.append(raw.strip())
        elif open_key is not None:
            if mode == "status" and current is not None:
                current[open_key] += "\n" + raw
            elif mode == "result":
                result_bundle[open_key] = result_bundle.get(open_key, "") + "\n" + raw
        elif raw.strip():
            raw_errors.append(raw)
    flush_multiline()
    if current is not None:
        statuses.append({"code": 0, **current})

    started: list[str] = []
    passed: list[str] = []
    failures: list[str] = []
    errors: list[str] = []
    skipped: list[str] = []
    checkpoints: list[str] = []
    for item in statuses:
        cls = item.get("class") or ""
        test = item.get("test") or ""
        name = f"{cls}#{test}" if cls and test else ""
        code = item.get("code")
        if name:
            if code == 1 and name not in started:
                started.append(name)
            elif code == 0:
                if name not in passed:
                    passed.append(name)
            elif code == -2:
                failures.append(name)
            elif code == -1:
                errors.append(name)
            elif code in (-3, -4):
                skipped.append(name)
        checkpoint = item.get("checkpoint")
        if checkpoint:
            checkpoints.append(checkpoint)
    stream = result_bundle.get("stream") or ""
    stream += "\n" + (result_bundle.get("stack") or "")
    reported: int | None = None
    ok_match = re.search(r"OK \((\d+) tests?\)", stream)
    if ok_match:
        reported = int(ok_match.group(1))
    else:
        run_match = re.search(r"Tests run:\s*(\d+),\s*Failures:\s*(\d+)", stream)
        if run_match:
            reported = int(run_match.group(1))
    summary_failures = 0
    failure_match = re.search(r"Failures:\s*(\d+)", stream)
    if failure_match:
        summary_failures = int(failure_match.group(1))
    tests_run = reported if reported is not None else len(started)
    return {
        "tests_run": tests_run,
        "started": started,
        "passed": passed,
        "failures": failures,
        "errors": errors,
        "skipped": skipped,
        "summary_failures": summary_failures,
        "checkpoints": checkpoints,
        "final_code": final_code,
        "failed_lines": failed_lines,
        "result_stream": result_bundle.get("stream"),
        "events": [
            {key: value for key, value in item.items() if key in ("code", "class", "test", "checkpoint", "row", "current", "numtests")}
            for item in statuses
        ],
    }


def result_problems(parsed: dict, *, require_checkpoints: bool = True) -> list[str]:
    problems = []
    if parsed["final_code"] is None:
        problems.append("no INSTRUMENTATION_CODE (runner did not finish)")
    elif parsed["final_code"] != -1:
        problems.append(f"instrumentation finished with code {parsed['final_code']}")
    if parsed["failed_lines"]:
        problems.append("; ".join(parsed["failed_lines"]))
    if parsed["tests_run"] <= 0:
        problems.append("zero tests ran")
    if parsed["summary_failures"]:
        problems.append(f"{parsed['summary_failures']} failures in the runner summary")
    if parsed["failures"]:
        problems.append("failed tests: " + ", ".join(parsed["failures"]))
    if parsed["errors"]:
        problems.append("errored tests: " + ", ".join(parsed["errors"]))
    if parsed["skipped"]:
        problems.append("skipped tests: " + ", ".join(parsed["skipped"]))
    if parsed["tests_run"] > 0 and len(parsed["passed"]) != parsed["tests_run"]:
        problems.append(f"{len(parsed['passed'])} passed of {parsed['tests_run']} reported tests")
    if require_checkpoints and not parsed["checkpoints"]:
        problems.append("no checkpoints were emitted")
    return problems


def blocked_checkpoints(parsed: dict) -> list[str]:
    return [item for item in parsed["checkpoints"] if "blocked" in item.lower() or item.lower().startswith("unmet")]


# ---- artifacts and screenshots ----

def image_luminance(data: bytes) -> float:
    if data[:8] != PNG_SIGNATURE:
        raise CheckError("not a PNG image")
    pos = 8
    width = height = bit_depth = color_type = interlace = 0
    idat = b""
    while pos + 8 <= len(data):
        length = struct.unpack(">I", data[pos:pos + 4])[0]
        kind = data[pos + 4:pos + 8]
        chunk = data[pos + 8:pos + 8 + length]
        pos += 12 + length
        if kind == b"IHDR":
            width, height, bit_depth, color_type, _compression, _filter, interlace = struct.unpack(">IIBBBBB", chunk)
        elif kind == b"IDAT":
            idat += chunk
        elif kind == b"IEND":
            break
    if width <= 0 or height <= 0:
        raise CheckError("PNG has no pixels")
    if bit_depth != 8 or interlace != 0 or color_type not in (0, 2, 4, 6):
        raise CheckError(f"unsupported PNG (depth={bit_depth}, color={color_type}, interlace={interlace})")
    channels = {0: 1, 2: 3, 4: 2, 6: 4}[color_type]
    stride = width * channels
    raw = zlib.decompress(idat)
    previous = bytearray(stride)
    total = 0.0
    samples = 0
    offset = 0
    for _row in range(height):
        filter_type = raw[offset]
        offset += 1
        line = bytearray(raw[offset:offset + stride])
        offset += stride
        if filter_type == 1:
            for x in range(channels, stride):
                line[x] = (line[x] + line[x - channels]) & 255
        elif filter_type == 2:
            for x in range(stride):
                line[x] = (line[x] + previous[x]) & 255
        elif filter_type == 3:
            for x in range(stride):
                left = line[x - channels] if x >= channels else 0
                line[x] = (line[x] + ((left + previous[x]) >> 1)) & 255
        elif filter_type == 4:
            for x in range(stride):
                left = line[x - channels] if x >= channels else 0
                up = previous[x]
                corner = previous[x - channels] if x >= channels else 0
                estimate = left + up - corner
                da = abs(estimate - left)
                db = abs(estimate - up)
                dc = abs(estimate - corner)
                predictor = left if (da <= db and da <= dc) else (up if db <= dc else corner)
                line[x] = (line[x] + predictor) & 255
        elif filter_type != 0:
            raise CheckError(f"unsupported PNG filter {filter_type}")
        step = channels * 4
        for x in range(0, stride, step):
            if channels <= 2:
                grey = line[x]
                r = g = b = grey
            else:
                r, g, b = line[x], line[x + 1], line[x + 2]
            total += 0.2126 * r + 0.7152 * g + 0.0722 * b
            samples += 1
        previous = line
    if samples == 0:
        raise CheckError("PNG produced no samples")
    return total / samples


def pull_screenshots(serial: str, run_id: str, preset: str, row: str, out_root: pathlib.Path) -> list[dict]:
    for segment in (run_id, preset, row):
        if not SEGMENT.match(segment):
            raise CheckError(f"invalid artifact path segment: {segment!r}")
    relative = f"cache/parity/{run_id}/{preset}/{row}"
    listed = adb(serial, ["shell", "run-as", TARGET, "ls", "-1", relative], check=False)
    names = [line.strip() for line in (listed.stdout or "").splitlines() if line.strip().endswith(".png")]
    if listed.returncode != 0 or not names:
        raise CheckError(f"{serial}: missing screenshots under {relative}: {(listed.stderr or listed.stdout).strip()}")
    destination = out_root / run_id / preset / row
    destination.mkdir(parents=True, exist_ok=True)
    images: list[dict] = []
    for name in names:
        if not SEGMENT.match(name):
            raise CheckError(f"refusing unsafe screenshot name: {name!r}")
        data = adb_bytes(serial, ["exec-out", "run-as", TARGET, "cat", f"{relative}/{name}"])
        if len(data) <= 0 or data[:8] != PNG_SIGNATURE:
            raise CheckError(f"{serial}: empty or invalid PNG {relative}/{name}")
        width = struct.unpack(">I", data[16:20])[0] if len(data) >= 24 else 0
        height = struct.unpack(">I", data[20:24])[0] if len(data) >= 24 else 0
        if width <= 0 or height <= 0:
            raise CheckError(f"{serial}: PNG has no pixels: {relative}/{name}")
        path = destination / name
        path.write_bytes(data)
        images.append({
            "name": name,
            "path": str(path),
            "bytes": len(data),
            "width": width,
            "height": height,
        })
    return images


# ---- presets ----

class PresetEnvironment:
    """Applies device-level preset state and always restores the original values."""

    def __init__(self, serial: str, preset: str, role: str, api: int):
        self.serial = serial
        self.preset = preset
        self.role = role
        self.api = api
        self.restore: list[tuple[str, object]] = []

    def __enter__(self) -> "PresetEnvironment":
        try:
            if self.preset in ("font200", "ko-font200-320"):
                if self.api < 34:
                    raise CheckError(f"{self.serial}: system font scale 2.0 requires API 34+ (device is {self.api})")
                self._set_font_scale(2.0)
                self.verify_font_scale(2.0)
            if self.preset == "ko-font200-320":
                self._set_width_dp(320)
                self.verify_width_dp(320)
            if self.preset == "fold":
                if self.role != "fold":
                    raise CheckError(f"{self.serial}: the fold preset needs the foldable AVD")
                before = dp_bounds(self.serial)
                result = adb(self.serial, ["emu", "fold"], check=False)
                if result.returncode != 0 or "KO:" in (result.stdout + result.stderr):
                    raise CheckError(f"{self.serial}: emu fold failed: {(result.stdout + result.stderr).strip()}")
                self.restore.append(("fold", True))
                changed = False
                deadline = time.monotonic() + 10
                while time.monotonic() < deadline:
                    after = dp_bounds(self.serial)
                    if (after["width_px"], after["height_px"]) != (before["width_px"], before["height_px"]):
                        changed = True
                        break
                    time.sleep(0.3)
                if not changed:
                    raise CheckError(f"{self.serial}: emu fold did not change the display")
            if self.preset == "tablet":
                if self.role == "tablet":
                    bounds = dp_bounds(self.serial)
                    if bounds["smallest_width_dp"] < 840:
                        raise CheckError(f"{self.serial}: tablet is only {bounds['smallest_width_dp']}dp")
                else:
                    before = dp_bounds(self.serial)
                    result = adb(self.serial, ["emu", "resize-display", "2"], check=False)
                    if result.returncode != 0 or "KO" in (result.stdout + result.stderr):
                        raise CheckError(f"{self.serial}: emu resize-display 2 failed: {(result.stdout + result.stderr).strip()}")
                    self.restore.append(("resize-display", 0))
                    deadline = time.monotonic() + 10
                    while time.monotonic() < deadline:
                        if dp_bounds(self.serial)["smallest_width_dp"] >= 840:
                            break
                        time.sleep(0.3)
                    bounds = dp_bounds(self.serial)
                    if bounds["smallest_width_dp"] < 840:
                        raise CheckError(
                            f"{self.serial}: resize-display 2 did not reach 840dp (got {bounds['smallest_width_dp']}dp; was {before['smallest_width_dp']}dp)",
                        )
        except Exception:
            self._restore()
            raise
        return self

    def __exit__(self, exc_type, exc, tb) -> None:
        self._restore()

    def _restore(self) -> None:
        while self.restore:
            kind, value = self.restore.pop()
            try:
                if kind == "fold" and value:
                    adb(self.serial, ["emu", "unfold"], check=False)
                elif kind == "resize-display":
                    adb(self.serial, ["emu", "resize-display", str(value)], check=False)
                elif kind == "font":
                    raw = str(value)
                    if raw in ("null", "", "None"):
                        shell(self.serial, "settings", "delete", "system", "font_scale", check=False)
                    else:
                        shell(self.serial, "settings", "put", "system", "font_scale", raw, check=False)
                elif kind == "size":
                    raw = str(value)
                    if raw in ("null", "", "None"):
                        shell(self.serial, "wm", "size", "reset", check=False)
                    else:
                        width, height = raw.split("x", 1)
                        shell(self.serial, "wm", "size", f"{width}x{height}", check=False)
            except Exception as error:  # restoration must still try every step
                print(f"warning: could not restore {kind}: {error}", file=sys.stderr)

    def _set_font_scale(self, value: float) -> None:
        raw = shell(self.serial, "settings", "get", "system", "font_scale", check=False).stdout.strip()
        self.restore.append(("font", raw))
        shell(self.serial, "settings", "put", "system", "font_scale", f"{value:g}")

    def verify_font_scale(self, value: float) -> None:
        raw = shell(self.serial, "settings", "get", "system", "font_scale").stdout.strip()
        try:
            parsed = float(raw)
        except ValueError:
            parsed = -1.0
        if abs(parsed - value) > 0.01:
            raise CheckError(f"{self.serial}: font_scale is {raw!r}, expected {value}")

    def _set_width_dp(self, dp: int) -> None:
        width, height, _override = wm_size(self.serial)
        density, _ = wm_density(self.serial)
        original = f"{width}x{height}" if re.search(r"Override size:", shell(self.serial, "wm", "size").stdout) else "null"
        self.restore.append(("size", original))
        target_px = round(dp * density / 160)
        if width <= height:
            new_height = round(target_px * height / width)
            size = f"{target_px}x{new_height}"
        else:
            new_width = round(target_px * width / height)
            size = f"{new_width}x{target_px}"
        shell(self.serial, "wm", "size", size)

    def verify_width_dp(self, dp: int) -> None:
        bounds = dp_bounds(self.serial)
        if abs(bounds["smallest_width_dp"] - dp) > 2:
            raise CheckError(f"{self.serial}: smallest width is {bounds['smallest_width_dp']}dp, expected about {dp}dp")


# ---- preflight / arguments ----

def choose_apks(args: argparse.Namespace) -> tuple[pathlib.Path, pathlib.Path]:
    if args.apk or args.test_apk:
        if not (args.apk and args.test_apk):
            raise CheckError("Pass both --apk and --test-apk, or neither")
        return pathlib.Path(args.apk), pathlib.Path(args.test_apk)
    return default_parity_apks()


def selected_rows(args: argparse.Namespace) -> list[str]:
    if not args.row:
        return list(ROWS)
    rows = [item.strip() for item in args.row.split(",") if item.strip()]
    for row in rows:
        if row not in ROWS:
            raise CheckError(f"Unknown row {row!r}; allowed: {', '.join(ROWS)}")
    return rows


def selected_presets(args: argparse.Namespace) -> list[str]:
    if not args.preset:
        return list(PRESETS)
    presets = [item.strip() for item in args.preset.split(",") if item.strip()]
    for preset in presets:
        if preset not in PRESETS:
            raise CheckError(f"Unknown preset {preset!r}; allowed: {', '.join(PRESETS)}")
    return presets


def build_jobs(args: argparse.Namespace) -> list[dict]:
    rows = selected_rows(args)
    presets = selected_presets(args)
    jobs: list[dict] = []
    for preset in presets:
        for row in rows:
            if preset == "ko-font200-320" and row not in SMALL_TEXT_PRESETS:
                continue
            if preset in ("light", "dark", "ko", "font200", "ko-font200-320"):
                role = "phone"
                serial = args.phone_avd
            elif preset == "fold":
                role = "fold"
                serial = args.fold_avd
            else:
                role = "tablet" if args.tablet_avd else "phone"
                serial = args.tablet_avd or args.phone_avd
            if not serial:
                raise CheckError(
                    f"Preset {preset!r} needs " + ("--fold-avd" if role == "fold" else "--phone-avd" if role == "phone" else "--tablet-avd or --phone-avd"),
                )
            jobs.append({"preset": preset, "row": row, "role": role, "serial": serial})
    return jobs


def ensure_outside_repo(out: pathlib.Path) -> pathlib.Path:
    resolved = out.resolve()
    root = repo_root().resolve()
    if resolved == root or root in resolved.parents:
        raise CheckError(f"--out must stay outside the repository: {resolved}")
    resolved.mkdir(parents=True, exist_ok=True)
    return resolved


def check_repo_commit() -> str | None:
    try:
        return run(["git", "-C", str(repo_root()), "rev-parse", "HEAD"]).stdout.strip()
    except (CheckError, OSError):
        return None


def run_preflight(args: argparse.Namespace, apk: pathlib.Path, test_apk: pathlib.Path, jobs: list[dict]) -> dict:
    inspected = inspect_isolated_apks(apk, test_apk)
    avds: dict[str, dict] = {}
    expected = {
        "phone": args.phone_avd_name,
        "fold": args.fold_avd_name,
        "tablet": args.tablet_avd_name,
    }
    for job in jobs:
        serial = job["serial"]
        if serial not in avds:
            avds[serial] = validate_avd(serial, job["role"], expected.get(job["role"]))
        elif avds[serial]["role"] != job["role"]:
            raise CheckError(f"{serial}: used as both {avds[serial]['role']} and {job['role']}")
    if args.out:
        ensure_outside_repo(pathlib.Path(args.out))
    return {
        "apks": {
            "target": {key: inspected["target"][key] for key in ("path", "package", "version_name", "version_code", "sha256")},
            "test": {key: inspected["test"][key] for key in ("path", "package", "version_name", "version_code", "sha256")},
        },
        "devices": avds,
        "jobs": jobs,
    }


# ---- parity run ----

def run_job(job: dict, run_id: str, out_root: pathlib.Path, env_before: dict) -> dict:
    serial = job["serial"]
    preset = job["preset"]
    row = job["row"]
    started = time.monotonic()
    result = adb(
        serial,
        [
            "shell", "am", "instrument", "-w", "-r",
            "-e", "class", f"{PARITY_CLASS}#journey",
            "-e", "row", row,
            "-e", "run", run_id,
            "-e", "token", run_id,
            "-e", "preset", preset,
            INSTRUMENTATION,
        ],
        timeout=600,
        check=False,
    )
    elapsed = round(time.monotonic() - started, 3)
    output = ((result.stdout or "") + "\n" + (result.stderr or "")).strip()
    parsed = parse_instrumentation(output)
    problems = list(result_problems(parsed))
    if result.returncode != 0:
        problems.append(f"am instrument exited {result.returncode}")
    blocked = blocked_checkpoints(parsed)
    if blocked:
        problems.append("blocked substeps: " + ", ".join(blocked))
    images: list[dict] = []
    if not problems:
        try:
            images = pull_screenshots(serial, run_id, preset, row, out_root)
        except CheckError as error:
            problems.append(str(error))
    directory = out_root / run_id / preset / row
    directory.mkdir(parents=True, exist_ok=True)
    (directory / "instrument.txt").write_text(output, encoding="utf-8")
    outcome = "pass" if not problems else ("blocked" if blocked and not [p for p in problems if not p.startswith("blocked substeps")] else "fail")
    after: dict = {}
    try:
        after = device_snapshot(serial)
    except CheckError:
        after = {}
    record = {
        "preset": preset,
        "row": row,
        "role": job["role"],
        "serial": serial,
        "outcome": outcome,
        "problems": problems,
        "elapsed_seconds": elapsed,
        "parsed": parsed,
        "images": images,
        "environment": {"before": env_before, "after": after},
        "artifact_dir": str(directory),
    }
    (directory / "result.json").write_text(json.dumps(record, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return record


def dark_mode_problems(records: list[dict]) -> list[str]:
    images: dict[tuple[str, str], dict[str, dict]] = {}
    for record in records:
        images[(record["preset"], record["row"])] = {item["name"]: item for item in record["images"]}
    cache: dict[str, float] = {}

    def luminance(item: dict) -> float:
        path = item["path"]
        if path not in cache:
            cache[path] = image_luminance(pathlib.Path(path).read_bytes())
        return cache[path]

    problems: list[str] = []
    for (preset, row), dark_images in sorted(images.items()):
        if preset != "dark" or not dark_images:
            continue
        light_images = images.get(("light", row), {})
        matched = [name for name in dark_images if name in light_images]
        try:
            if matched:
                pairs = [(luminance(dark_images[name]), luminance(light_images[name]), name) for name in matched]
                if not any(dark + 5 < light for dark, light, _name in pairs):
                    problems.append(
                        f"dark preset did not render darker than light for {row} "
                        f"(pairs: {[(round(d), round(l), n) for d, l, n in pairs[:3]]})",
                    )
            elif min(luminance(item) for item in dark_images.values()) > 130:
                problems.append(f"dark preset screenshots for {row} are not dark")
        except CheckError as error:
            problems.append(f"dark preset screenshot check failed for {row}: {error}")
    return problems


def run_parity(args: argparse.Namespace) -> int:
    apk, test_apk = choose_apks(args)
    jobs = build_jobs(args)
    if args.preflight:
        summary = run_preflight(args, apk, test_apk, jobs)
        print(json.dumps(summary, indent=2, ensure_ascii=False))
        return 0
    if not args.out:
        raise CheckError("--out DIR is required")
    out_root = ensure_outside_repo(pathlib.Path(args.out))
    inspected = inspect_isolated_apks(apk, test_apk)
    avds: dict[str, dict] = {}
    sessions: dict[str, dict] = {}
    expected = {"phone": args.phone_avd_name, "fold": args.fold_avd_name, "tablet": args.tablet_avd_name}
    for job in jobs:
        serial = job["serial"]
        if serial not in avds:
            avds[serial] = validate_avd(serial, job["role"], expected.get(job["role"]))
        elif avds[serial]["role"] != job["role"]:
            raise CheckError(f"{serial}: used as both {avds[serial]['role']} and {job['role']}")
        if serial not in sessions:
            sessions[serial] = install_and_verify(serial, inspected)

    run_id = time.strftime("%Y%m%d-%H%M%S", time.gmtime()) + "-" + secrets.token_hex(3)
    manifest: dict = {
        "run": run_id,
        "commit": check_repo_commit(),
        "started_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "apks": {
            "target": {key: inspected["target"][key] for key in ("path", "package", "version_name", "version_code", "sha256")},
            "test": {key: inspected["test"][key] for key in ("path", "package", "version_name", "version_code", "sha256")},
        },
        "installed": sessions,
        "avds": avds,
        "jobs": [],
    }
    records: list[dict] = []
    problems: list[str] = []
    for job in jobs:
        serial = job["serial"]
        before = device_snapshot(serial)
        try:
            with PresetEnvironment(serial, job["preset"], job["role"], avds[serial]["api"]):
                record = run_job(job, run_id, out_root, before)
        except CheckError as error:
            directory = out_root / run_id / job["preset"] / job["row"]
            directory.mkdir(parents=True, exist_ok=True)
            record = {
                "preset": job["preset"],
                "row": job["row"],
                "role": job["role"],
                "serial": job["role"],
                "outcome": "fail",
                "problems": [str(error)],
                "elapsed_seconds": 0,
                "parsed": None,
                "images": [],
                "environment": {"before": before, "after": {}},
                "artifact_dir": str(directory),
            }
        records.append(record)
        manifest["jobs"].append(record)
        if record["outcome"] != "pass":
            problems.extend(f"{job['preset']}/{job['row']}: {item}" for item in record["problems"])
        print(f"{job['preset']:>16} {job['row']:<10} {record['outcome'].upper():<7} {record['elapsed_seconds']}s")
    problems.extend(dark_mode_problems(records))
    manifest["outcomes"] = {
        "passed": sum(1 for item in records if item["outcome"] == "pass"),
        "failed": sum(1 for item in records if item["outcome"] == "fail"),
        "blocked": sum(1 for item in records if item["outcome"] == "blocked"),
    }
    manifest["unmet_dependencies"] = sorted({
        checkpoint
        for item in records
        for checkpoint in (item.get("parsed") or {}).get("checkpoints", [])
        if "blocked" in checkpoint.lower() or checkpoint.lower().startswith("unmet")
    })
    manifest["problems"] = problems
    manifest["finished_at"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    (out_root / run_id / "manifest.json").write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8",
    )
    print(f"artifacts: {out_root / run_id}")
    if problems:
        print("\nFailures:\n  - " + "\n  - ".join(problems), file=sys.stderr)
        return 1
    return 0


# ---- manual phone run ----

def run_manual_phone(args: argparse.Namespace) -> int:
    serial = args.manual_phone
    if not serial:
        raise CheckError("--manual-phone needs an explicit serial")
    state = adb(serial, ["get-state"], timeout=15).stdout.strip()
    if state != "device":
        raise CheckError(f"{serial}: device is not ready ({state!r})")
    apk, test_apk = choose_apks(args)
    inspected = inspect_isolated_apks(apk, test_apk)
    session = install_and_verify(serial, inspected)
    class_name = TYPING_CLASS if args.manual_class == "typing" else DAILY_CLASS
    result = adb(
        serial,
        ["shell", "am", "instrument", "-w", "-r", "-e", "class", class_name, f"{RUNNER_PACKAGE}/{RUNNER_CLASS}"],
        timeout=900,
        check=False,
    )
    output = ((result.stdout or "") + "\n" + (result.stderr or "")).strip()
    parsed = parse_instrumentation(output)
    problems = list(result_problems(parsed, require_checkpoints=False))
    if result.returncode != 0:
        problems.append(f"am instrument exited {result.returncode}")
    summary = {
        "serial": serial,
        "class": class_name,
        "installed": session,
        "outcome": "pass" if not problems else "fail",
        "problems": problems,
        "parsed": parsed,
        "instrument_output": output,
        "no_presets": True,
        "no_artifacts": True,
    }
    if args.out:
        out_root = pathlib.Path(args.out).resolve()
        out_root.mkdir(parents=True, exist_ok=True)
        stamp = time.strftime("%Y%m%d-%H%M%S", time.gmtime()) + "-" + secrets.token_hex(2)
        (out_root / f"phone-{stamp}.json").write_text(
            json.dumps(summary, indent=2, ensure_ascii=False) + "\n", encoding="utf-8",
        )
    print(json.dumps({key: summary[key] for key in ("serial", "class", "outcome", "problems")}, indent=2))
    if problems:
        print(output[-4000:], file=sys.stderr)
        return 1
    return 0


def parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--phone-avd", metavar="SERIAL")
    p.add_argument("--fold-avd", metavar="SERIAL")
    p.add_argument("--tablet-avd", metavar="SERIAL")
    p.add_argument("--phone-avd-name")
    p.add_argument("--fold-avd-name")
    p.add_argument("--tablet-avd-name")
    p.add_argument("--out", metavar="DIR")
    p.add_argument("--row", metavar="ID", help="comma-separated row ids (default: all)")
    p.add_argument("--preset", help="comma-separated presets (default: full matrix)")
    p.add_argument("--preflight", action="store_true", help="validate APKs and devices without installing")
    p.add_argument("--apk", help="isolated target APK (default: the isolated build output)")
    p.add_argument("--test-apk", help="isolated instrumentation APK")
    p.add_argument("--manual-phone", metavar="SERIAL", help="authorized manual run with the two isolated APKs")
    p.add_argument("--manual-class", choices=["typing", "daily"], default="typing")
    return p


def main(argv: list[str] | None = None) -> int:
    args = parser().parse_args(argv)
    try:
        if args.manual_phone:
            return run_manual_phone(args)
        return run_parity(args)
    except CheckError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
