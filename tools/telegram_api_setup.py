"""Register a Telegram API application, by driving my.telegram.org.

Reading the channels you subscribe to needs an api_id and api_hash issued to
your own account. There is no API for getting them — the only route is the web
form — so this drives it: it asks Telegram to send you a login code, waits for
you to pass the code in, creates the app if you have not got one, and prints
the credentials.

The browser is visible on purpose. This is your account, and you should be able
to see exactly what is being typed into it.

    python tools/telegram_api_setup.py --phone +447700900000

It then waits for the code, which Telegram sends to your Telegram app (not by
SMS), to appear in the file it names. Write it there and it carries on.
"""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import sys
import time

from playwright.sync_api import sync_playwright

CODE_WAIT_SECONDS = 600


def wait_for_code(path: pathlib.Path) -> str:
    """Block until the code file holds something that looks like a code."""
    print(f"\n>>> Telegram has sent a login code to your Telegram app.")
    print(f">>> Put it in this file and I will carry on:\n    {path}\n", flush=True)
    deadline = time.time() + CODE_WAIT_SECONDS
    while time.time() < deadline:
        if path.exists():
            code = path.read_text(encoding="utf-8").strip()
            # Taken verbatim. The web login code is not always digits, and
            # stripping it down to the digits turns a good code into a bad one.
            if code:
                return code
        time.sleep(1.0)
    raise TimeoutError("no code arrived within ten minutes")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--phone", required=True, help="the number on the Telegram account, e.g. +447700900000")
    ap.add_argument("--code-file", default="", help="where to watch for the login code")
    ap.add_argument("--out", default="tools/.telegram_api.json", help="where to write the credentials")
    ap.add_argument("--headless", action="store_true")
    args = ap.parse_args()

    code_file = pathlib.Path(args.code_file or (pathlib.Path(args.out).parent / ".telegram_code"))
    code_file.parent.mkdir(parents=True, exist_ok=True)
    if code_file.exists():
        code_file.unlink()

    with sync_playwright() as p:
        browser = p.chromium.launch(headless=args.headless)
        page = browser.new_page()
        page.goto("https://my.telegram.org/auth", wait_until="domcontentloaded")
        page.fill("#my_login_phone", args.phone)
        # The phone form posts over AJAX and reveals the code field in place,
        # so submit the form itself rather than hunting for a button — the page
        # has two, and clicking the wrong one navigates away.
        page.eval_on_selector("#my_send_form", "f => f.requestSubmit ? f.requestSubmit() : f.submit()")
        page.wait_for_selector("#my_password", state="visible", timeout=60_000)

        # Two ways in, whichever happens first: the code appears in the file,
        # or it gets typed straight into the window, which is the account
        # owner's own business and needs nothing from here.
        print(f"\n>>> Telegram has sent a login code to your Telegram app."
              f"\n>>> Type it into the browser window, or write it into:\n    {code_file}\n", flush=True)
        deadline = time.time() + CODE_WAIT_SECONDS
        while time.time() < deadline:
            if "/auth" not in page.url or page.query_selector("#my_password") is None:
                break  # signed in by hand
            if code_file.exists() and code_file.read_text(encoding="utf-8").strip():
                page.fill("#my_password", code_file.read_text(encoding="utf-8").strip())
                page.eval_on_selector("#my_login_form", "f => f.requestSubmit ? f.requestSubmit() : f.submit()")
                page.wait_for_load_state("domcontentloaded")
                break
            time.sleep(1.0)

        page.goto("https://my.telegram.org/apps", wait_until="domcontentloaded")
        text = page.inner_text("body")
        if "App api_id" not in text:
            # No app yet: the form asks for a title and short name, and nothing
            # else matters — the credentials are per account, not per app.
            page.fill("#app_title", "Gold Desk")
            page.fill("#app_shortname", "golddesk")
            page.fill("#app_url", "https://localhost/")
            page.select_option("#app_platform", "other")
            page.fill("#app_desc", "Personal signal ingest")
            page.click("button:has-text('Create application')")
            page.wait_for_load_state("domcontentloaded")

        # The page shows both values as read-only spans. Read them out of the
        # markup rather than guessing at their order in the DOM.
        html = page.content()
        api_id = re.search(r"App api_id:.*?>(\d{4,10})<", html, re.S)
        api_hash = re.search(r"App api_hash:.*?>([0-9a-f]{32})<", html, re.S)
        if not api_id or not api_hash:
            pathlib.Path("tools/.telegram_apps_page.html").write_text(html, encoding="utf-8")
            raise RuntimeError("could not read the credentials; page saved to tools/.telegram_apps_page.html")
        api_id, api_hash = api_id.group(1), api_hash.group(1)
        out = pathlib.Path(args.out)
        out.write_text(json.dumps({"api_id": api_id, "api_hash": api_hash}, indent=2), encoding="utf-8")
        print(f"api_id={api_id}\napi_hash={api_hash}\nwritten to {out}")
        browser.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
