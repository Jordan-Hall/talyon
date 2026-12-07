"""Run both branded APK lifecycle tests on an emulator and a fresh simulated broker.

Build the APKs and examples/mobile_verification first. No broker credentials are read.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import urllib.request

from engine_e2e import available_port, clean_environment

ROOT = Path(__file__).resolve().parents[1]
PACKAGES = {"golddesk": "com.golddesk.mobile", "tmt": "com.golddesk.mobile.tmt"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, default=Path("C:/Android/sdk/platform-tools/adb.exe"))
    parser.add_argument("--serial", default="emulator-5554")
    parser.add_argument("--brand", choices=("all", *PACKAGES), default="all")
    parser.add_argument("--output-dir", type=Path, default=ROOT / ".audit")
    args = parser.parse_args()
    args.output_dir.mkdir(parents=True, exist_ok=True)
    directory = Path(tempfile.mkdtemp(prefix="android-e2e-", dir=args.output_dir))
    report = {"serial": args.serial, "directory": str(directory), "brands": []}

    def adb(*command, timeout=120):
        result = subprocess.run([str(args.adb), "-s", args.serial, *command],
                                capture_output=True, text=True, encoding="utf8", errors="replace", timeout=timeout)
        if result.returncode:
            raise RuntimeError(f"adb {' '.join(command)}: {result.stderr or result.stdout}")
        return result.stdout

    assert args.serial.startswith("emulator-") and adb("shell", "getprop", "ro.kernel.qemu").strip() == "1", "Use an Android emulator"
    assert adb("shell", "getprop", "sys.boot_completed").strip() == "1", "Wait for emulator boot"
    executable = Path.home() / ".cargo-target/debug/examples/mobile_verification.exe"
    assert executable.is_file(), "Build examples/mobile_verification first"
    brands = list(PACKAGES) if args.brand == "all" else [args.brand]
    for brand in brands:
        package = PACKAGES[brand]
        evidence = directory / brand
        evidence.mkdir()
        apk = ROOT / f"android/app/build/outputs/apk/{brand}/debug/app-{brand}-debug.apk"
        test_apk = ROOT / f"android/app/build/outputs/apk/androidTest/{brand}/debug/app-{brand}-debug-androidTest.apk"
        assert apk.is_file() and test_apk.is_file(), f"Build both {brand} APKs first"
        row = {"brand": brand, "apk_sha256": hashlib.sha256(apk.read_bytes()).hexdigest(),
               "test_apk_sha256": hashlib.sha256(test_apk.read_bytes()).hexdigest(), "passed": False}
        report["brands"].append(row)
        port = available_port()
        with (evidence / "engine.log").open("w", encoding="utf8") as engine_log:
            process = subprocess.Popen([str(executable), str(evidence / "engine"), f"127.0.0.1:{port}"],
                env=clean_environment(), stdout=engine_log, stderr=subprocess.STDOUT,
                creationflags=subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0)
            try:
                deadline = time.monotonic() + 30
                while True:
                    assert process.poll() is None, "Simulated engine exited"
                    request = urllib.request.Request(f"http://127.0.0.1:{port}/state", headers={"Authorization": "Bearer local-verification-only"})
                    try:
                        with urllib.request.urlopen(request, timeout=3) as response:
                            state = json.load(response)
                        if state.get("login") == 1:
                            assert state["server"] == "Sim" and state["engine"]["transport"] == "sim"
                            break
                    except OSError:
                        pass
                    if time.monotonic() > deadline:
                        raise RuntimeError("Simulated account did not initialize")
                    time.sleep(0.2)
                adb("install", "-r", str(apk))
                adb("install", "-r", str(test_apk))
                adb("shell", "pm", "grant", package, "android.permission.POST_NOTIFICATIONS")
                # A fresh install asks to run in the background, and the
                # system prompt covers the app until it is answered.
                adb("shell", "dumpsys", "deviceidle", "whitelist", f"+{package}")
                # Captures from an earlier run would pass for this one's.
                adb("shell", "rm", "-rf", f"/sdcard/Android/data/{package}/files/verification")
                adb("logcat", "-c")
                started = time.monotonic()
                result = adb("shell", "am", "instrument", "-w", "-r", "-e", "class", "com.golddesk.mobile.OrderLifecycleTest",
                             "-e", "verificationUrl", f"http://10.0.2.2:{port}",
                             f"{package}.test/androidx.test.runner.AndroidJUnitRunner", timeout=480)
                (evidence / "instrumentation.log").write_text(result, encoding="utf8")
                (evidence / "logcat.txt").write_text(adb("logcat", "-d"), encoding="utf8")
                row["seconds"] = round(time.monotonic() - started, 3)
                merged = adb("shell", "am", "instrument", "-w", "-r", "-e", "class", "com.golddesk.mobile.MergedTradesDeviceTest",
                             "-e", "verificationUrl", f"http://10.0.2.2:{port}",
                             f"{package}.test/androidx.test.runner.AndroidJUnitRunner", timeout=480)
                (evidence / "instrumentation-merge.log").write_text(merged, encoding="utf8")
                row["passed"] = "OK (2 tests)" in result and "OK (1 test)" in merged and "FAILURES!!!" not in result + merged
                # The engine answers with its last poll: judge one made after the tests ended.
                ended = time.time() * 1000
                deadline = time.monotonic() + 15
                while True:
                    with urllib.request.urlopen(request, timeout=3) as response:
                        state = json.load(response)
                    if state["timestamp_ms"] > ended:
                        break
                    if time.monotonic() > deadline:
                        raise RuntimeError("No account snapshot after the tests")
                    time.sleep(0.2)
                (evidence / "final-state.json").write_text(json.dumps(state, indent=2), encoding="utf8")
                row["flat"] = not state["positions"] and not state["orders"] and not state["engine"]["uncertain"]
                row["passed"] = row["passed"] and row["flat"] and not state["engine"]["armed"]
                adb("pull", f"/sdcard/Android/data/{package}/files/verification", str(evidence / "ui"))
            except Exception as error:
                row["error"] = str(error)
            finally:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
                (directory / "evidence.json").write_text(json.dumps(report, indent=2), encoding="utf8")
        print(f"{'PASS' if row['passed'] else 'FAIL'} {brand}: {evidence}", flush=True)
        if not row["passed"]:
            return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
