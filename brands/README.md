# Brand Packs & Brand-Aware Signal Channels

Talyon separates the **source-available platform & SDK** (this repository) from
**private white-label brands and signal channels**.

Nothing private — no brand logos, no signing keystores, no private Hub URLs,
and no real signal channel IDs — is stored in this repository. Instead, each
brand lives in an external **Brand Pack** directory (for example in a private
GitHub repository checked out by CI/CD).

## Brand Pack Layout

```text
my-brand-pack/
├── brand.json               # Matches brands/brand-pack.schema.json
├── channels.json            # Optional brand-aware signal channel rules
├── android/
│   └── res/
│       ├── drawable/ic_launcher_foreground.xml
│       └── values/ic_launcher_background.xml
├── ios/
│   └── Assets.xcassets/
└── desktop/
    └── icon.png
```

## How CI/CD Builds Every Brand

1. **Public standalone build (default):** builds the neutral **Talyon** brand
   defined in [`design/tokens.json`](../design/tokens.json) with zero pre-configured
   signal channels.
2. **Multi-brand CI/CD build:** trigger
   [`.github/workflows/build-brands.yml`](../.github/workflows/build-brands.yml)
   (or invoke it as a reusable workflow from your private brands repo) passing
   `brand_pack_repo` and a matrix of brand IDs. The workflow:
   - merges each pack's `brand.json` into `design/tokens.json`,
   - copies its Android/iOS/Desktop icons into the flavour resource folders,
   - injects its brand-scoped `channels.json` into the runtime/Hub config, and
   - builds the signed Android APK, iOS archive, Web bundle, and Desktop
     installers for every brand in parallel.

## Local Brand Overlay Testing

Pass `-PbrandOverlay=/path/to/my-brand-pack/brand.json` to Gradle (or set
`TALYON_BRAND_OVERLAY`) to add a local brand flavour alongside `talyon` without
modifying tracked files.
