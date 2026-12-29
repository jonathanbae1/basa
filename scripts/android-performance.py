#!/usr/bin/env python3
"""Profiles and measures the release-equivalent Android builds.

Standard library only. Collection touches only `dev.basa.android.test.collect`; measurement touches only
`dev.basa.android.test.benchmark`. Every adb call names an explicit serial and nothing is uninstalled or cleared.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import pathlib
import re
import shutil
import statistics
import subprocess
import sys
import time
import xml.etree.ElementTree as ET
import zipfile

COLLECT_PACKAGE = "dev.basa.android.test.collect"
BENCHMARK_PACKAGE = "dev.basa.android.test.benchmark"
ISOLATED_PACKAGE = "dev.basa.android.test"
DAILY_PACKAGE = "dev.basa.android.dev"
RELEASE_PACKAGE = "dev.basa.android"
ACTIVITY = "dev.basa.android.app.MainActivity"
PROFILE_RECEIVER = "androidx.profileinstaller.ProfileInstallReceiver"
SKIP_FILE_ACTION = "androidx.profileinstaller.action.SKIP_FILE"
SAVE_PROFILE_ACTION = "androidx.profileinstaller.action.SAVE_PROFILE"
PROFILE_ENTRY = "assets/dexopt/baseline.prof"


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
            if directory.is_dir() and (directory / "aapt2").is_file():
                parts = tuple(int(part) if part.isdigit() else 0 for part in directory.name.split("."))
                versions.append((parts, directory / "aapt2"))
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


def adb(serial: str, args: list[str], *, timeout: int = 120, check: bool = True) -> subprocess.CompletedProcess[str]:
    if not serial:
        raise CheckError("Refusing an adb command without an explicit serial")
    return run([adb_path(), "-s", serial, *args], timeout=timeout, check=check)


def adb_bytes(serial: str, args: list[str], *, timeout: int = 120) -> bytes:
    if not serial:
        raise CheckError("Refusing an adb command without an explicit serial")
    try:
        result = subprocess.run([adb_path(), "-s", serial, *args], capture_output=True, timeout=timeout)
    except subprocess.TimeoutExpired as error:
        raise CheckError(f"timed out after {timeout}s: {' '.join(args)}") from error
    if result.returncode != 0:
        raise CheckError(result.stderr.decode("utf-8", "replace").strip())
    return result.stdout


def shell(serial: str, *args: str, timeout: int = 60, check: bool = True) -> subprocess.CompletedProcess[str]:
    return adb(serial, ["shell", *args], timeout=timeout, check=check)


def sha256_file(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def ensure_outside_repo(out: pathlib.Path) -> pathlib.Path:
    resolved = out.resolve()
    root = repo_root().resolve()
    if resolved == root or root in resolved.parents:
        raise CheckError(f"--out must stay outside the repository: {resolved}")
    resolved.mkdir(parents=True, exist_ok=True)
    return resolved


# ---- APK manifest inspection ----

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
            match = re.match(r"^(?:[^=]+:)?([A-Za-z0-9_]+)(?:\(0x[0-9A-Fa-f]+\))?=(.*)$", line[3:])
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


def _int_or_none(value: str | None) -> int | None:
    try:
        return int(value) if value not in (None, "") else None
    except ValueError:
        return None


def _float_or_none(value: str | None) -> float | None:
    try:
        return float(value) if value not in (None, "", "null") else None
    except ValueError:
        return None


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
        profile = archive.getinfo(PROFILE_ENTRY) if PROFILE_ENTRY in entries else None
    libs = sorted({entry.split("/")[1] for entry in entries if entry.startswith("lib/") and len(entry.split("/")) >= 3})
    return {
        "path": str(apk),
        "package": manifest["attrs"].get("package"),
        "version_code": _int_or_none(manifest["attrs"].get("versionCode")),
        "version_name": manifest["attrs"].get("versionName"),
        "min_sdk": _int_or_none(uses_sdk["attrs"].get("minSdkVersion")) if uses_sdk else None,
        "target_sdk": _int_or_none(uses_sdk["attrs"].get("targetSdkVersion")) if uses_sdk else None,
        "debuggable": (application or {}).get("attrs", {}).get("debuggable") == "true",
        "instrumentation": instruments,
        "libs": libs,
        "entries": set(entries),
        "profile_entry_bytes": profile.file_size if profile else None,
        "sha256": sha256_file(apk),
    }


def expected_package(mode: str) -> str:
    return COLLECT_PACKAGE if mode == "collect" else BENCHMARK_PACKAGE


def inspect_build_apk(apk: pathlib.Path, mode: str) -> dict:
    expected = expected_package(mode)
    info = manifest_of(apk)
    problems: list[str] = []
    if info["package"] != expected:
        problems.append(f"APK package is {info['package']!r}, expected {expected!r}")
    if info["package"] in (DAILY_PACKAGE, RELEASE_PACKAGE, ISOLATED_PACKAGE):
        problems.append("refusing a debug/daily/isolated/release APK for profiling or measurement")
    if info["debuggable"]:
        problems.append(f"{expected} must be non-debuggable")
    if not info["version_name"] or info["version_code"] is None:
        problems.append("APK has no versionName/versionCode")
    if info["libs"] != ["arm64-v8a"] or "lib/arm64-v8a/libbasa_ffi.so" not in info["entries"]:
        problems.append(f"APK is not arm64-only with libbasa_ffi.so (libs={info['libs']})")
    if info["instrumentation"]:
        problems.append(f"{expected} must not be an instrumentation target: {info['instrumentation']}")
    if mode == "measure" and not info["profile_entry_bytes"]:
        problems.append(f"benchmark APK is missing {PROFILE_ENTRY}")
    if problems:
        raise CheckError("APK inspection failed:\n  - " + "\n  - ".join(problems))
    return info


def default_apk(mode: str) -> pathlib.Path:
    directory = repo_root() / "android/app/build/outputs/apk" / mode
    candidates = sorted(directory.glob("*.apk")) if directory.is_dir() else []
    if len(candidates) != 1:
        raise CheckError(f"Cannot pick the {mode} APK; pass --apk. Found {candidates}")
    return candidates[0]


# ---- device validation and snapshot ----

def prop(serial: str, name: str) -> str:
    return shell(serial, "getprop", name).stdout.strip()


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


def account_count(serial: str) -> int:
    text = shell(serial, "dumpsys", "account", check=False).stdout
    return len(re.findall(r"Account\s*\{\s*name=", text))


def page_size(serial: str) -> int | None:
    raw = shell(serial, "getconf", "PAGE_SIZE", check=False).stdout.strip()
    size = _int_or_none(raw)
    if size is None:
        size = _int_or_none(prop(serial, "ro.product.page_size"))
    return size


def validate_device(serial: str, mode: str) -> dict:
    if not serial:
        raise CheckError("--serial is required")
    state = adb(serial, ["get-state"], timeout=15).stdout.strip()
    if state != "device":
        raise CheckError(f"{serial}: device is not ready ({state!r})")
    qemu = prop(serial, "ro.kernel.qemu") == "1"
    if mode == "collect":
        if not re.fullmatch(r"emulator-\d+", serial) or not qemu:
            raise CheckError(f"{serial}: profile collection requires an explicit disposable emulator serial")
        if account_count(serial) > 0:
            raise CheckError(f"{serial}: refusing an emulator with personal accounts")
    abi = prop(serial, "ro.product.cpu.abi")
    if abi != "arm64-v8a":
        raise CheckError(f"{serial}: CPU ABI is {abi!r}, expected arm64-v8a")
    api = _int_or_none(prop(serial, "ro.build.version.sdk"))
    if api is None or api < 31:
        raise CheckError(f"{serial}: API level {api} is below 31")
    if mode == "collect" and api < 34:
        raise CheckError(f"{serial}: profile collection requires API 34+ (device is {api})")
    if not screen_unlocked(serial):
        raise CheckError(f"{serial}: the device is locked or asleep; unlock it first")
    return {
        "serial": serial,
        "emulator": qemu,
        "api": api,
        "abi": abi,
        "page_size": page_size(serial),
        "avd_name": prop(serial, "ro.boot.qemu.avd_name") or None,
    }


def device_snapshot(serial: str) -> dict:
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
    brightness = shell(serial, "settings", "get", "system", "screen_brightness", check=False).stdout.strip()
    peak_refresh = shell(serial, "settings", "get", "system", "peak_refresh_rate", check=False).stdout.strip()
    min_refresh = shell(serial, "settings", "get", "system", "min_refresh_rate", check=False).stdout.strip()
    thermal = shell(serial, "dumpsys", "thermalservice", check=False).stdout
    thermal_status = re.search(r"(?:mStatus|Thermal Status)\s*[:=]\s*(\d+)", thermal)
    return {
        "sdk": _int_or_none(prop(serial, "ro.build.version.sdk")),
        "release": prop(serial, "ro.build.version.release"),
        "fingerprint": prop(serial, "ro.build.fingerprint") or None,
        "device": prop(serial, "ro.product.model") or None,
        "abi": prop(serial, "ro.product.cpu.abi"),
        "avd_name": prop(serial, "ro.boot.qemu.avd_name") or None,
        "webview_package": webview.group(1).strip() if webview else None,
        "webview_version": webview.group(2).strip() if webview else None,
        "locale": locale_raw or None,
        "theme": night.group(1) if night else None,
        "font_scale": _float_or_none(font_raw),
        "brightness": brightness or None,
        "peak_refresh_rate": peak_refresh or None,
        "min_refresh_rate": min_refresh or None,
        "page_size": page_size(serial),
        "thermal_status": int(thermal_status.group(1)) if thermal_status else None,
        "accounts": account_count(serial),
    }


# ---- install and installed verification ----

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
    parts = dump.split(f"Package [{package}]", 1)
    if len(parts) != 2:
        raise CheckError(f"{serial}: dumpsys package has no entry for {package}")
    section = parts[1]
    version_name = re.search(r"versionName=(\S+)", section)
    version_code = re.search(r"versionCode=(\d+)", section)
    path = remote_apk_path(serial, package)
    digest = shell(serial, "sha256sum", path).stdout.strip().split()
    if not digest or not re.fullmatch(r"[0-9a-f]{64}", digest[0]):
        raise CheckError(f"{serial}: could not read the installed digest of {package}")
    return {
        "package": package,
        "path": path,
        "version_name": version_name.group(1) if version_name else None,
        "version_code": int(version_code.group(1)) if version_code else None,
        "sha256": digest[0],
    }


def install_and_verify(serial: str, info: dict) -> dict:
    package = info["package"]
    result = adb(serial, ["install", "-r", str(info["path"])], timeout=300, check=False)
    if result.returncode != 0 or "Success" not in (result.stdout + result.stderr):
        raise CheckError(f"{serial}: install failed for {package}: {(result.stdout + result.stderr).strip()}")
    installed = installed_info(serial, package)
    problems = []
    if installed["version_name"] != info["version_name"]:
        problems.append(f"installed versionName {installed['version_name']} != APK {info['version_name']}")
    if installed["version_code"] != info["version_code"]:
        problems.append(f"installed versionCode {installed['version_code']} != APK {info['version_code']}")
    if installed["sha256"] != info["sha256"]:
        problems.append("installed APK digest differs from the inspected APK")
    if problems:
        raise CheckError(f"{serial}: installed verification failed:\n  - " + "\n  - ".join(problems))
    return installed


# ---- result parsers ----

def parse_am_start(text: str) -> dict:
    status = re.search(r"Status:\s*(\S+)", text)
    total = re.search(r"TotalTime:\s*(\d+)", text)
    wait = re.search(r"WaitTime:\s*(\d+)", text)
    this_time = re.search(r"ThisTime:\s*(\d+)", text)
    return {
        "status": status.group(1) if status else None,
        "total_time_ms": int(total.group(1)) if total else None,
        "wait_time_ms": int(wait.group(1)) if wait else None,
        "this_time_ms": int(this_time.group(1)) if this_time else None,
    }


def parse_meminfo(text: str) -> dict:
    total = re.search(r"TOTAL PSS:\s*(\d+)", text)
    if not total:
        summary = re.search(r"App Summary(.*?)(?:\n\s*\n|\Z)", text, re.S)
        if summary:
            total = re.search(r"\bTOTAL:\s*(\d+)", summary.group(1))
    swap = re.search(r"TOTAL SWAP PSS:\s*(\d+)", text)
    pss_kb = int(total.group(1)) if total else None
    return {
        "total_pss_kb": pss_kb,
        "total_pss_mib": round(pss_kb / 1024, 2) if pss_kb is not None else None,
        "swap_pss_kb": int(swap.group(1)) if swap else None,
    }


def parse_meminfo_processes(text: str) -> dict[str, int]:
    processes: dict[str, int] = {}
    section = re.search(r"Total PSS by process:(.*?)(?:\n\s*\n|\Z)", text, re.S)
    if not section:
        return processes
    for line in section.group(1).splitlines():
        match = re.match(r"\s*([\d,]+)K:\s+(.+?)(?:\s+\(pid[^)]*\))?\s*$", line)
        if match:
            try:
                processes[match.group(2).strip()] = int(match.group(1).replace(",", ""))
            except ValueError:
                continue
    return processes


def parse_battery(text: str) -> dict:
    charge = re.search(r"Charge counter:\s*(-?\d+)", text)
    level = re.search(r"level:\s*(\d+)", text)
    temperature = re.search(r"temperature:\s*(-?\d+)", text)
    voltage = re.search(r"voltage:\s*(\d+)", text)
    return {
        "charge_counter_uah": int(charge.group(1)) if charge else None,
        "level_percent": int(level.group(1)) if level else None,
        "temperature_c": round(int(temperature.group(1)) / 10, 1) if temperature else None,
        "voltage_mv": int(voltage.group(1)) if voltage else None,
    }


def nearest_rank(values: list[float], percent: float) -> float | None:
    if not values:
        return None
    ordered = sorted(values)
    rank = max(1, math.ceil(percent / 100 * len(ordered)))
    return ordered[min(rank, len(ordered)) - 1]


def summarize_samples(values: list[float]) -> dict:
    if not values:
        return {"count": 0, "median": None, "p95": None, "min": None, "max": None}
    return {
        "count": len(values),
        "median": round(statistics.median(values), 3),
        "p95": round(nearest_rank(values, 95), 3),
        "min": round(min(values), 3),
        "max": round(max(values), 3),
    }


def parse_dexopt(text: str, package: str) -> dict:
    lines = text.splitlines()
    start = None
    for index, line in enumerate(lines):
        if f"[{package}]" in line:
            start = index
            break
    if start is None:
        return {"lines": [], "status": None}
    collected: list[str] = []
    for line in lines[start:]:
        if collected and line.strip().startswith("Package [") and package not in line:
            break
        collected.append(line)
        if len(collected) > 10:
            break
    status = None
    for line in collected[1:] or collected:
        match = re.search(r"status=([A-Za-z0-9_-]+)", line)
        if match:
            status = match.group(1)
            break
    return {"lines": [line.strip() for line in collected[:6]], "status": status}


# ---- UI dumping for the collection drive ----

class UiDump:
    def __init__(self, serial: str):
        self.serial = serial

    def nodes(self) -> list[dict]:
        shell(self.serial, "uiautomator", "dump", "/sdcard/basa-window.xml", check=True, timeout=30)
        try:
            raw = adb_bytes(self.serial, ["exec-out", "cat", "/sdcard/basa-window.xml"])
        finally:
            shell(self.serial, "rm", "-f", "/sdcard/basa-window.xml", check=False)
        if not raw.strip():
            return []
        try:
            root = ET.fromstring(raw.decode("utf-8", "replace"))
        except ET.ParseError as error:
            raise CheckError(f"uiautomator dump was not XML: {error}") from error
        nodes: list[dict] = []
        for node in root.iter("node"):
            bounds = node.attrib.get("bounds", "")
            match = re.match(r"\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]", bounds)
            rect = tuple(int(value) for value in match.groups()) if match else None
            nodes.append({
                "text": node.attrib.get("text", ""),
                "desc": node.attrib.get("content-desc", ""),
                "class": node.attrib.get("class", ""),
                "clickable": node.attrib.get("clickable") == "true",
                "rect": rect,
            })
        return nodes

    def wait(self, label: str, predicate, timeout: float = 12.0) -> list[dict]:
        deadline = time.monotonic() + timeout
        last: list[dict] = []
        while time.monotonic() < deadline:
            last = self.nodes()
            if predicate(last):
                return last
            time.sleep(0.4)
        raise CheckError(f"UI drive timed out waiting for {label}")

    def tap_rect(self, rect: tuple[int, int, int, int]) -> None:
        left, top, right, bottom = rect
        x = (left + right) // 2
        y = (top + bottom) // 2
        shell(self.serial, "input", "tap", str(x), str(y))

    def tap_text(self, text: str, timeout: float = 10.0) -> None:
        nodes = self.wait(f"text {text!r}", lambda ns: any(node["text"] == text and node["rect"] for node in ns), timeout)
        node = next(node for node in nodes if node["text"] == text and node["rect"])
        self.tap_rect(node["rect"])

    def tap_desc(self, desc: str, timeout: float = 10.0) -> None:
        nodes = self.wait(f"description {desc!r}", lambda ns: any(node["desc"] == desc and node["rect"] for node in ns), timeout)
        node = next(node for node in nodes if node["desc"] == desc and node["rect"])
        self.tap_rect(node["rect"])

    def wait_for_class(self, class_fragment: str, timeout: float = 10.0) -> list[dict]:
        return self.wait(
            f"class containing {class_fragment!r}",
            lambda ns: any(class_fragment in node["class"] and node["rect"] for node in ns),
            timeout,
        )

    def type_into(self, rect: tuple[int, int, int, int], text: str) -> None:
        self.tap_rect(rect)
        escaped = text.replace(" ", "%s")
        shell(self.serial, "input", "text", escaped)

    def press_back(self) -> None:
        shell(self.serial, "input", "keyevent", "KEYCODE_BACK")
        time.sleep(0.4)


def keyboard_shown(serial: str) -> bool:
    dump = shell(serial, "dumpsys", "input_method", check=False).stdout
    return "mInputShown=true" in dump


def hide_keyboard(serial: str, timeout: float = 4.0) -> None:
    if not keyboard_shown(serial):
        return
    shell(serial, "input", "keyevent", "KEYCODE_BACK")
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if not keyboard_shown(serial):
            return
        time.sleep(0.25)
    raise CheckError(f"{serial}: the soft keyboard stayed open after Back")


def foreground_package(serial: str) -> str | None:
    windows = shell(serial, "dumpsys", "window", check=False).stdout
    focus = re.search(r"mCurrentFocus=Window\{[^}]*\s+([A-Za-z0-9_.]+)/", windows)
    if focus:
        return focus.group(1)
    activities = shell(serial, "dumpsys", "activity", "activities", check=False).stdout
    resumed = re.search(r"(?:topResumedActivity|mResumedActivity)=ActivityRecord\{[^}]*\s([A-Za-z0-9_]+)/", activities)
    if resumed:
        return resumed.group(1)
    return None


def wait_foreground(serial: str, package: str, timeout: float = 12.0) -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if foreground_package(serial) == package:
            return
        time.sleep(0.25)
    raise CheckError(f"{serial}: {package} is not in the foreground")


def start_cold(serial: str, package: str) -> str:
    shell(serial, "am", "force-stop", package)
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        if not shell(serial, "pidof", package, check=False).stdout.strip():
            break
        time.sleep(0.2)
    result = shell(serial, "am", "start", "-W", "-n", f"{package}/{ACTIVITY}", timeout=60, check=False)
    output = (result.stdout or "") + (result.stderr or "")
    if result.returncode != 0 or "Error:" in output:
        raise CheckError(f"{serial}: could not start {package}: {output.strip()}")
    return output


def drive_collection_journey(serial: str, package: str, log: list[dict]) -> None:
    ui = UiDump(serial)
    log.append({"step": "start", "time": time.monotonic(), "detail": parse_am_start(start_cold(serial, package))})
    wait_foreground(serial, package)
    ui.wait("Home tab", lambda ns: any(node["text"] == "Home" for node in ns))
    log.append({"step": "home", "time": time.monotonic()})

    ui.tap_text("Search")
    search_nodes = ui.wait_for_class("EditText")
    field = next(node for node in search_nodes if "EditText" in node["class"] and node["rect"])
    ui.type_into(field["rect"], "a")
    chrome = {"Home", "Tasks", "Inbox", "Search", "Capture", "Retry", "OK", "Cancel", "Save"}
    def candidate(node: dict) -> bool:
        return bool(node["rect"] and node["text"] and node["text"] not in chrome and "EditText" not in node["class"])
    results = ui.wait("a search result", lambda ns: any(candidate(node) for node in ns), timeout=15)
    clickable = [node for node in results if candidate(node) and node["clickable"]]
    plain = [node for node in results if candidate(node)]
    result = (clickable or plain)[0]
    ui.tap_rect(result["rect"])
    log.append({"step": "open page", "time": time.monotonic(), "title": result["text"]})
    webviews = ui.wait_for_class("WebView", timeout=15)
    webview = next(node for node in webviews if "WebView" in node["class"] and node["rect"])
    rect = webview["rect"]
    top = rect[1] + max(1, (rect[3] - rect[1]) // 4)
    ui.tap_rect((rect[0], top, rect[2], min(rect[3], top + 80)))
    ui.type_into((rect[0], top, rect[2], min(rect[3], top + 80)), " profile")
    log.append({"step": "edit page", "time": time.monotonic()})

    hide_keyboard(serial)
    ui.press_back()
    ui.wait(
        "the tab bar after leaving the page",
        lambda ns: any(node["text"] == "Home" for node in ns) and any(node["text"] == "Tasks" for node in ns),
        timeout=12,
    )
    ui.tap_text("Tasks")
    ui.wait(
        "Tasks screen",
        lambda ns: any(node["text"] == "Home" for node in ns) and not any("EditText" in node["class"] for node in ns),
    )
    log.append({"step": "tasks", "time": time.monotonic()})

    ui.tap_desc("Quick capture")
    capture_markers = ("Capture", "Capture a note or task", "New page", "From a template")
    ui.wait(
        "capture sheet",
        lambda ns: any(
            node["text"] and any(marker in node["text"] for marker in capture_markers)
            for node in ns
        ),
    )
    log.append({"step": "capture", "time": time.monotonic()})
    ui.press_back()
    ui.wait(
        "capture to close",
        lambda ns: not any(
            node["text"] and any(marker in node["text"] for marker in capture_markers)
            for node in ns
        ),
        timeout=6,
    )


def broadcast_skip_profile_installer(serial: str, package: str) -> str:
    output = shell(
        serial, "am", "broadcast", "-a", SKIP_FILE_ACTION,
        "-n", f"{package}/{PROFILE_RECEIVER}",
        "--es", "EXTRA_SKIP_FILE_OPERATION", "WRITE_SKIP_FILE",
        timeout=30,
    ).stdout
    if "Broadcast completed" not in output or "Exception" in output:
        raise CheckError(f"{serial}: could not skip the profile installer: {output.strip()}")
    return output.strip()


def broadcast_save_profile(serial: str, package: str) -> str:
    output = shell(
        serial, "am", "broadcast", "-a", SAVE_PROFILE_ACTION,
        "-n", f"{package}/{PROFILE_RECEIVER}",
        timeout=30,
    ).stdout
    if "Broadcast completed: result=-1" not in output:
        raise CheckError(f"{serial}: SAVE_PROFILE did not report success: {output.strip()}")
    return output.strip()


def clean_profile_text(text: str) -> tuple[str, int]:
    seen: set[str] = set()
    kept: list[str] = []
    dropped_tests = 0
    for line in text.splitlines():
        stripped = line.rstrip()
        if not stripped:
            continue
        if re.search(r"(?:L?(?:androidx/test|org/junit|kotlin/test)/|Ldev/basa/android/[A-Za-z0-9_$]*Test[;>-])", stripped):
            dropped_tests += 1
            continue
        if stripped in seen:
            continue
        seen.add(stripped)
        kept.append(stripped)
    if not kept:
        raise CheckError("the collected profile is empty")
    if not any("Ldev/basa/android/" in line for line in kept):
        raise CheckError("the collected profile contains no app classes")
    return "\n".join(kept) + "\n", dropped_tests


def pull_profman_text(serial: str, package: str) -> bytes:
    remote = f"/data/misc/profman/{package}-primary.prof.txt"
    try:
        return adb_bytes(serial, ["exec-out", "cat", remote])
    except CheckError as first:
        if prop(serial, "ro.debuggable") != "1":
            raise CheckError(f"{serial}: cannot read {remote}: {first}") from first
        adb(serial, ["root"], check=False)
        adb(serial, ["wait-for-device"], timeout=30)
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline and adb(serial, ["get-state"], check=False).stdout.strip() != "device":
            time.sleep(0.3)
        return adb_bytes(serial, ["exec-out", "cat", remote])


# ---- collection ----

def run_collect(args: argparse.Namespace) -> int:
    serial = args.serial
    if not serial:
        raise CheckError("--serial is required")
    apk = pathlib.Path(args.apk) if args.apk else default_apk("collect")
    info = inspect_build_apk(apk, "collect")
    device = validate_device(serial, "collect")
    out = ensure_outside_repo(pathlib.Path(args.out)) if args.out else None
    summary = {"mode": "collect", "apk": {key: info[key] for key in ("path", "package", "version_name", "version_code", "sha256")}, "device": device}
    if args.preflight:
        print(json.dumps(summary, indent=2))
        return 0
    if out is None:
        raise CheckError("--out DIR is required")
    directory = out / "collect"
    directory.mkdir(parents=True, exist_ok=True)
    installed = install_and_verify(serial, info)
    summary["installed"] = installed
    before = device_snapshot(serial)
    commands: list[dict] = []

    def step(label: str, result: subprocess.CompletedProcess[str] | None = None, output: str | None = None) -> None:
        if result is None:
            commands.append({"step": label, "code": 0, "output": (output or "")[:2000]})
        else:
            commands.append({"step": label, "code": result.returncode, "output": ((result.stdout or "") + (result.stderr or "")).strip()[:2000]})

    step("skip_profile_installer", output=broadcast_skip_profile_installer(serial, COLLECT_PACKAGE))
    step("force_stop", shell(serial, "am", "force-stop", COLLECT_PACKAGE, check=False))
    step("compile_verify", run_adb(serial, ["shell", "cmd", "package", "compile", "-f", "-m", "verify", COLLECT_PACKAGE], check=False))
    step("clear_art_profiles", shell(serial, "pm", "art", "clear-app-profiles", COLLECT_PACKAGE, check=False))

    drive_log: list[dict] = []
    drive_collection_journey(serial, COLLECT_PACKAGE, drive_log)
    time.sleep(5.0)
    save_output = broadcast_save_profile(serial, COLLECT_PACKAGE)
    commands.append({"step": "save_profile", "output": save_output})
    step("force_stop_after_save", shell(serial, "am", "force-stop", COLLECT_PACKAGE, check=False))
    dump_result = shell(serial, "pm", "dump-profiles", "--dump-classes-and-methods", COLLECT_PACKAGE, check=False, timeout=120)
    commands.append({"step": "dump_profiles", "code": dump_result.returncode, "output": ((dump_result.stdout or "") + (dump_result.stderr or "")).strip()[:4000]})
    try:
        raw = pull_profman_text(serial, COLLECT_PACKAGE)
    except CheckError as pull_error:
        dump_output = (dump_result.stdout or "") + (dump_result.stderr or "")
        if "Ldev/basa/android/" in dump_output:
            raw = dump_output.encode("utf-8")
        else:
            raise pull_error
    (directory / "profile-raw.txt").write_bytes(raw)
    try:
        raw_text = raw.decode("utf-8")
    except UnicodeDecodeError as error:
        raise CheckError("the dumped profile is not UTF-8 text") from error
    cleaned, dropped = clean_profile_text(raw_text)
    candidate = directory / "baseline-prof.txt"
    candidate.write_text(cleaned, encoding="utf-8")
    manifest = {
        "mode": "collect",
        "started_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "apk": summary["apk"],
        "device": device,
        "environment_before": before,
        "environment_after": device_snapshot(serial),
        "installed": installed,
        "commands": commands,
        "drive": drive_log,
        "profile": {
            "raw_bytes": len(raw),
            "raw_lines": len(raw_text.splitlines()),
            "clean_bytes": candidate.stat().st_size,
            "clean_lines": len(cleaned.splitlines()),
            "dropped_test_lines": dropped,
            "candidate": str(candidate),
            "sha256": sha256_file(candidate),
            "note": "review the candidate, copy it to app/src/main/baseline-prof.txt, rebuild and run verify-profile",
        },
    }
    (directory / "manifest.json").write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps(manifest["profile"], indent=2))
    return 0


def run_adb(serial: str, args: list[str], *, check: bool = True, timeout: int = 60) -> subprocess.CompletedProcess[str]:
    return adb(serial, args, check=check, timeout=timeout)


# ---- verify profile in an APK ----

def run_verify_profile(args: argparse.Namespace) -> int:
    if not args.apk:
        raise CheckError("--apk is required for verify-profile")
    apk = pathlib.Path(args.apk)
    info = manifest_of(apk)
    if info["package"] not in (RELEASE_PACKAGE, BENCHMARK_PACKAGE):
        raise CheckError(f"verify-profile expects the release or benchmark APK, got {info['package']!r}")
    if info["debuggable"]:
        raise CheckError("the verified APK must not be debuggable")
    if not info["profile_entry_bytes"]:
        raise CheckError(f"{apk} has no non-empty {PROFILE_ENTRY}")
    with zipfile.ZipFile(apk) as archive:
        data = archive.read(PROFILE_ENTRY)
    if not data:
        raise CheckError(f"{PROFILE_ENTRY} is empty")
    print(json.dumps({
        "apk": str(apk),
        "package": info["package"],
        "version_name": info["version_name"],
        "version_code": info["version_code"],
        "profile_entry": PROFILE_ENTRY,
        "profile_bytes": len(data),
        "profile_sha256": hashlib.sha256(data).hexdigest(),
        "apk_sha256": info["sha256"],
    }, indent=2))
    return 0


# ---- measurement ----

def compile_package(serial: str, package: str, mode: str) -> str:
    if mode == "none":
        result = shell(serial, "dumpsys", "package", "dexopt", check=False)
        return parse_dexopt(result.stdout, package)["status"] or "unmeasured"
    shell(serial, "cmd", "package", "compile", "-f", "-m", mode, package, timeout=180)
    deadline = time.monotonic() + 20
    status = None
    while time.monotonic() < deadline:
        dump = shell(serial, "dumpsys", "package", "dexopt", check=False).stdout
        status = parse_dexopt(dump, package)["status"]
        if status == mode:
            return status
        time.sleep(0.5)
    raise CheckError(f"{serial}: compilation status for {package} is {status!r}, expected {mode!r}")


def memory_measurement(serial: str, package: str) -> dict:
    app_dump = shell(serial, "dumpsys", "meminfo", package, check=False).stdout
    app = parse_meminfo(app_dump)
    full = shell(serial, "dumpsys", "meminfo", check=False).stdout
    processes = parse_meminfo_processes(full)
    renderers = {
        name: kb for name, kb in processes.items()
        if "sandboxed_process" in name or "webview" in name.lower()
    }
    process_table_seen = "Total PSS by process:" in full
    renderer_kb = sum(renderers.values()) if renderers else (0 if process_table_seen else None)
    combined_mib = None
    if app["total_pss_kb"] is not None and renderer_kb is not None:
        combined_mib = round((app["total_pss_kb"] + renderer_kb) / 1024, 2)
    return {
        "app": app,
        "renderer_processes_kb": renderers or None,
        "renderer_pss_mib": round(renderer_kb / 1024, 2) if renderer_kb is not None else None,
        "combined_mib": combined_mib,
        "source": "dumpsys meminfo",
    }


def wait_rendered(serial: str, package: str, timeout: float = 12.0) -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        foreground = shell(serial, "dumpsys", "window", check=False).stdout
        focus = re.search(r"mCurrentFocus=Window\{[^}]*\s+([A-Za-z0-9_.]+)/", foreground)
        if focus and focus.group(1) == package:
            return
        time.sleep(0.2)
    raise CheckError(f"{serial}: {package} did not reach the foreground after launch")


def run_measure(args: argparse.Namespace) -> int:
    serial = args.serial
    if not serial:
        raise CheckError("--serial is required")
    apk = pathlib.Path(args.apk) if args.apk else default_apk("benchmark")
    info = inspect_build_apk(apk, "measure")
    device = validate_device(serial, "measure")
    out = ensure_outside_repo(pathlib.Path(args.out)) if args.out else None
    summary = {"mode": "measure", "apk": {key: info[key] for key in ("path", "package", "version_name", "version_code", "sha256", "profile_entry_bytes")}, "device": device}
    if args.preflight:
        print(json.dumps(summary, indent=2))
        return 0
    if out is None:
        raise CheckError("--out DIR is required")
    directory = out / "measure"
    directory.mkdir(parents=True, exist_ok=True)
    installed = install_and_verify(serial, info)
    compiled = compile_package(serial, BENCHMARK_PACKAGE, args.compile)
    environment = device_snapshot(serial)
    battery_before = parse_battery(shell(serial, "dumpsys", "battery", check=False).stdout)
    samples_value = max(1, args.samples)

    launches: list[dict] = []
    for index in range(samples_value):
        output = start_cold(serial, BENCHMARK_PACKAGE)
        parsed = parse_am_start(output)
        wait_rendered(serial, BENCHMARK_PACKAGE)
        launches.append({"sample": index + 1, "parsed": parsed, "raw": output.strip()})
        (directory / f"launch-{index + 1:02d}.txt").write_text(output, encoding="utf-8")
    totals = [item["parsed"]["total_time_ms"] for item in launches if item["parsed"]["total_time_ms"] is not None]
    waits = [item["parsed"]["wait_time_ms"] for item in launches if item["parsed"]["wait_time_ms"] is not None]
    cold = {
        "samples": launches,
        "total_time_ms": summarize_samples(totals),
        "wait_time_ms": summarize_samples(waits),
        "targets": {"p50_le_ms": 800, "p95_le_ms": 1500},
    }
    cold["gates"] = {
        "p50": cold["total_time_ms"]["median"] is not None and cold["total_time_ms"]["median"] <= 800,
        "p95": cold["total_time_ms"]["p95"] is not None and cold["total_time_ms"]["p95"] <= 1500,
    }

    memory = memory_measurement(serial, BENCHMARK_PACKAGE)
    memory["gates"] = {
        "home_pss_le_150_mib": memory["combined_mib"] is not None and memory["combined_mib"] <= 150,
    }
    battery_after = parse_battery(shell(serial, "dumpsys", "battery", check=False).stdout)
    battery = {
        "before": battery_before,
        "after": battery_after,
        "delta_uah": (
            battery_after["charge_counter_uah"] - battery_before["charge_counter_uah"]
            if battery_before["charge_counter_uah"] is not None and battery_after["charge_counter_uah"] is not None
            else None
        ),
        "note": "snapshot around the measurement window; long-use battery runs are recorded separately",
    }
    dexopt_dump = shell(serial, "dumpsys", "package", "dexopt", check=False).stdout
    result = {
        "mode": "measure",
        "started_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "apk": summary["apk"],
        "installed": installed,
        "compile_mode": args.compile,
        "compile_status": compiled,
        "dexopt": parse_dexopt(dexopt_dump, BENCHMARK_PACKAGE),
        "environment": environment,
        "cold_start": cold,
        "memory": memory,
        "battery": battery,
        "unmeasured": {
            "open": "needs the joined editor trace",
            "typing": "needs the joined typing instrumentation",
            "scroll": "needs a Perfetto FrameTimeline pass",
            "battery_30min": "needs an integrated use-and-idle run",
        },
    }
    (directory / "result.json").write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps({
        "cold_start_ms": cold["total_time_ms"],
        "cold_start_gates": cold["gates"],
        "memory": memory,
        "compile_status": compiled,
        "result": str(directory / "result.json"),
    }, indent=2))
    failed = []
    if not cold["gates"]["p50"]:
        failed.append(f"cold start p50 {cold['total_time_ms']['median']}ms exceeds 800ms")
    if not cold["gates"]["p95"]:
        failed.append(f"cold start p95 {cold['total_time_ms']['p95']}ms exceeds 1500ms")
    if not memory["gates"]["home_pss_le_150_mib"]:
        failed.append(f"Home combined PSS {memory['combined_mib']}MiB is unmeasured or exceeds 150MiB")
    if failed:
        print("\nGates not met:\n  - " + "\n  - ".join(failed), file=sys.stderr)
        return 1
    return 0


def parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("mode", nargs="?", choices=["collect", "measure", "verify-profile"], help="what to do")
    p.add_argument("--serial", help="explicit adb serial (required for collect and measure)")
    p.add_argument("--out", metavar="DIR", help="artifact directory outside the repository")
    p.add_argument("--apk", help="collect: collect APK; measure or verify-profile: benchmark/release APK")
    p.add_argument("--preflight", action="store_true", help="validate APK and device without installing or profiling")
    p.add_argument("--samples", type=int, default=10, help="cold-start launches to measure (default 10)")
    p.add_argument("--compile", choices=["none", "verify", "speed-profile"], default="speed-profile",
                   help="benchmark compilation mode before measuring (default speed-profile)")
    return p


def main(argv: list[str] | None = None) -> int:
    args = parser().parse_args(argv)
    if not args.mode:
        parser().print_help()
        return 2
    try:
        if args.mode == "collect":
            return run_collect(args)
        if args.mode == "measure":
            return run_measure(args)
        return run_verify_profile(args)
    except CheckError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
