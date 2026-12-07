"""Open every screen of the native apps on an emulator: AllScreensTourTest.

Starts a fresh simulated broker (examples/mobile_verification) and the
in-memory hub (gd-hub examples/mobile_hub_verification), runs the tour for each
brand, and leaves per screen a screenshot and a pass/fail row under
.audit/e2e-all/<brand>/. A crash ends that brand's run; its FATAL EXCEPTION is
copied from logcat into crash.txt.

Build first, with the hub the tour expects baked in:
  GD_HUB_URL=http://10.0.2.2:9882 gradlew :app:assembleGolddeskDebug :app:assembleGolddeskDebugAndroidTest (and Tmt)
  cargo build -p gd-core --example mobile_verification; cargo build -p gd-hub --example mobile_hub_verification
No broker credentials are read; the hub holds synthetic people only.
"""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time
import urllib.request

from engine_e2e import available_port, clean_environment

ROOT = Path(__file__).resolve().parents[1]
PACKAGES = {"golddesk": "com.golddesk.mobile", "tmt": "com.golddesk.mobile.tmt"}
HUB_PORT = 9882
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", Path.home() / ".cargo-target"))


def wait_http(url, headers=None, ok=lambda body: True, seconds=60):
    deadline = time.monotonic() + seconds
    while True:
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers=headers or {}), timeout=3) as r:
                body = r.read()
                if ok(body):
                    return body
        except OSError:
            pass
        if time.monotonic() > deadline:
            raise RuntimeError(f"{url} did not answer")
        time.sleep(0.3)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--adb", type=Path, default=Path("C:/Android/sdk/platform-tools/adb.exe"))
    parser.add_argument("--serial", default="emulator-5554")
    parser.add_argument("--brand", choices=("all", *PACKAGES), default="all")
    parser.add_argument("--output-dir", type=Path, default=ROOT / ".audit" / "e2e-all")
    args = parser.parse_args()

    def adb(*command, timeout=120, check=True):
        result = subprocess.run([str(args.adb), "-s", args.serial, *command],
                                capture_output=True, text=True, encoding="utf8", errors="replace", timeout=timeout)
        if check and result.returncode:
            raise RuntimeError(f"adb {' '.join(command)}: {result.stderr or result.stdout}")
        return result.stdout

    assert args.serial.startswith("emulator-") and adb("shell", "getprop", "ro.kernel.qemu").strip() == "1", "Use an Android emulator"
    engine_exe = TARGET / "debug/examples/mobile_verification.exe"
    hub_exe = TARGET / "debug/examples/mobile_hub_verification.exe"
    assert engine_exe.is_file() and hub_exe.is_file(), "Build both verification examples first"
    scratch = Path(tempfile.mkdtemp(prefix="e2e-all-", dir=ROOT / ".audit"))
    summary = {}
    brands = list(PACKAGES) if args.brand == "all" else [args.brand]
    for brand in brands:
        package = PACKAGES[brand]
        evidence = args.output_dir / brand
        shutil.rmtree(evidence, ignore_errors=True)
        evidence.mkdir(parents=True)
        apk = ROOT / f"android/app/build/outputs/apk/{brand}/debug/app-{brand}-debug.apk"
        test_apk = ROOT / f"android/app/build/outputs/apk/androidTest/{brand}/debug/app-{brand}-debug-androidTest.apk"
        assert apk.is_file() and test_apk.is_file(), f"Build both {brand} APKs first"
        port = available_port()
        logs = (evidence / "engine.log").open("w", encoding="utf8"), (evidence / "hub.log").open("w", encoding="utf8")
        flags = subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0
        # A real broker's symbol list, as the native transport reports it: the
        # 1.0.46 Price alerts crash needed this many to show.
        engine_env = {**clean_environment(), "GD_SIM_SYMBOLS": "1500"}
        engine = subprocess.Popen([str(engine_exe), str(scratch / f"engine-{brand}"), f"127.0.0.1:{port}"],
                                  env=engine_env, stdout=logs[0], stderr=subprocess.STDOUT, creationflags=flags)
        hub = subprocess.Popen([str(hub_exe), str(HUB_PORT)], env=clean_environment(), stdout=logs[1], stderr=subprocess.STDOUT, creationflags=flags)
        row = {"passed": False}
        try:
            wait_http(f"http://127.0.0.1:{port}/state", {"Authorization": "Bearer local-verification-only"},
                      ok=lambda b: json.loads(b).get("login") == 1)
            wait_http(f"http://127.0.0.1:{HUB_PORT}/health")
            adb("shell", "am", "force-stop", package, check=False)
            adb("install", "-r", str(apk))
            adb("install", "-r", str(test_apk))
            adb("shell", "pm", "grant", package, "android.permission.POST_NOTIFICATIONS", check=False)
            adb("shell", "dumpsys", "deviceidle", "whitelist", f"+{package}")
            adb("logcat", "-c")
            started = time.monotonic()
            result = adb("shell", "am", "instrument", "-w", "-r", "-e", "class", "com.golddesk.mobile.AllScreensTourTest",
                         "-e", "verificationUrl", f"http://10.0.2.2:{port}",
                         f"{package}.test/androidx.test.runner.AndroidJUnitRunner", timeout=1800, check=False)
            row["seconds"] = round(time.monotonic() - started, 1)
            (evidence / "instrumentation.log").write_text(result, encoding="utf8")
            logcat = adb("logcat", "-d")
            (evidence / "logcat.txt").write_text(logcat, encoding="utf8")
            fatal = [m.start() for m in re.finditer(r"FATAL EXCEPTION", logcat)]
            if fatal:
                lines = logcat[fatal[0]:].splitlines()[:60]
                (evidence / "crash.txt").write_text("\n".join(lines), encoding="utf8")
            adb("pull", f"/sdcard/Android/data/{package}/files/e2e-all/.", str(evidence), check=False)
            row["crashed"] = bool(fatal)
            row["passed"] = "OK (1 test)" in result and not fatal
        except Exception as error:
            row["error"] = str(error)
        finally:
            for p in (engine, hub):
                p.terminate()
                try:
                    p.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    p.kill()
            for f in logs:
                f.close()
        summary[brand] = row
        (args.output_dir / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf8")
        print(f"{'PASS' if row['passed'] else 'FAIL'} {brand}: {evidence}", flush=True)
    return 0 if all(r["passed"] for r in summary.values()) else 1


if __name__ == "__main__":
    raise SystemExit(main())
