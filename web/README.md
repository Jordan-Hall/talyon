# Brand websites

The website each brand serves on its own domain: sign in, signal history in
plain English, channels and their records, a chart, the Android download and
the member's linked MT5 account numbers. gd-hub serves the built files and
picks the brand from the domain. See "Brand websites" in docs/HUB.md.

```
npm ci
npm run dev        # http://localhost:5173/?brand=talyon, /v1 goes to a hub on 127.0.0.1:8795
npm test           # vitest
npm run build      # typecheck, then build into dist/
```

Or `bash deploy/web/build.sh` from the repository root, which does all of it.

- `src/api`: the hub's endpoints, the decoders every reply goes through, and
  the session (access token in memory, refresh token in local storage).
- `src/brand`: which brand this is, and its colour.
- `src/signals`: signals in plain English.
- `src/chart`: the chart, drawn from any `BarSource`; the site's source is
  `GET /v1/market/bars`.
- `src/pages`: one file per area of the site.

Rules for this code: no `any`, every reply decoded before use, no
`dangerouslySetInnerHTML`, no inline scripts or styles in HTML (the hub's
security policy blocks them), and no request to anywhere but the site's own
origin. The installed app uses its explicitly configured HTTPS Hub for collaboration;
its trading requests must use the local broker runtime.

## Installed web app package

Build with an exact `VITE_HUB_ORIGIN`, then package the public output:

```powershell
$env:VITE_HUB_ORIGIN = 'https://your-hub.example'
npm run build
npm run test:iwa
npm run package:iwa -- --dist dist --output ../artifacts/terminal.swbn --version 0.1.0 --name 'Gold Desk' --icon /installed-app-icon.svg --key C:/outside-repository/iwa-signing-key.pem
```

Supply encrypted-key passphrases through `IWA_KEY_PASSPHRASE`. Keep the release
signing key outside the repository. The key determines the installed origin and
must be retained for updates. The packager requires release-build Hub metadata,
refuses linked resources and output inside public assets, and verifies the
signature against its independent public key. Existing output is never overwritten.
Both npm and pnpm lockfiles include the pinned bundle tools.
For TMT, use its app name and `--icon /installed-app-tmt-icon.svg`; both icons
reproduce the corresponding native launcher artwork.

For a disposable package test, replace `--key ...` with `--dev-key`. This generates
an ephemeral key in memory; its identity cannot be reused for updates. The
3 October development bundle verifies packaging only. Installation, Trusted
Types compatibility, signed-media access, exact-origin Hub CORS and broker
execution acceptance remain separate checks. Ordinary website URLs retain
History API navigation; installed-app internal routes use hashes so dynamic
routes reload from the bundled start document.
