"""Optional Playwright checks for the offline design fixture, NOT Android UI tests."""
from __future__ import annotations
import argparse
from pathlib import Path
from playwright.sync_api import sync_playwright


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--chromium', help='Optional host Chromium executable')
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    args.output.mkdir(parents=True, exist_ok=True)
    count = 0
    def check(condition: bool, label: str) -> None:
        nonlocal count
        assert condition, label
        count += 1
        print(f'PASS {label}')
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.chromium, headless=True, args=['--no-sandbox'])
        page = browser.new_page(viewport={'width': 1440, 'height': 1120}, device_scale_factor=1)
        page.route('**/*', lambda route: route.abort())
        errors = []
        page.on('pageerror', lambda error: errors.append(str(error)))
        page.set_content((root / 'docs/ui-preview.html').read_text(), wait_until='load')
        check('not an Android screenshot' in page.inner_text('.notes'), 'fixture labels separate mock from native application')
        check(not page.evaluate('document.documentElement.scrollWidth > innerWidth'), 'desktop layout has no horizontal overflow')
        page.screenshot(path=str(args.output / 'ui-overview.png'), full_page=True)
        page.get_by_role('button', name='Edit SL / TP', exact=True).click()
        check(page.locator('#entry').count() == 0, 'filled entry is read only')
        page.get_by_role('button', name='Back', exact=True).click()
        page.get_by_role('button', name='Take partial', exact=True).click()
        page.locator('#lots').fill('0.02')
        page.locator('#confirm').click()
        check('not perform a full close' in page.inner_text('#form-error'), 'partial does not turn into a full close')
        page.locator('#half').click()
        page.locator('#confirm').click()
        check('no broker request' in page.inner_text('#form-error'), 'valid fixture action is explicitly nontrading')
        page.screenshot(path=str(args.output / 'ui-partial.png'), full_page=True)
        page.locator('#back').click()
        page.locator('#pending-tab').click()
        check(page.locator('#pending').is_visible() and not page.locator('#positions').is_visible(), 'pending trades have their own tab')
        page.get_by_role('button', name='Edit entry / SL / TP', exact=True).click()
        page.locator('#entry').fill('')
        page.locator('#confirm').click()
        check('valid price' in page.inner_text('#form-error'), 'empty pending entry cannot be submitted')
        page.locator('#back').click()
        page.locator('#override').click()
        check(page.locator('#override').get_attribute('aria-checked') == 'false', 'explicit override-off action')
        page.locator('#override').click()
        check(page.locator('#override').get_attribute('aria-checked') == 'false' and 'Enable Low' in page.inner_text('#sheet-title'), 'enabling requires review rather than optimistic toggling')
        page.locator('#confirm').click()
        check(page.locator('#override').get_attribute('aria-checked') == 'true', 'confirmed fixture override is on')
        page.locator('#back').click()
        page.locator('#positions-tab').click()
        page.set_viewport_size({'width': 360, 'height': 920})
        check(not page.evaluate('document.documentElement.scrollWidth > innerWidth'), '360px layout has no horizontal overflow')
        page.screenshot(path=str(args.output / 'ui-mobile.png'), full_page=True)
        check(not errors, f'no browser script errors: {errors}')
        browser.close()
    print(f'{count} offline design-fixture checks passed; no Android rendering or broker connection was tested')


if __name__ == '__main__':
    main()
