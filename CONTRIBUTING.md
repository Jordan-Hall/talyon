# Contributing to Talyon

Thanks for contributing!

## Ground rules

- **Default branch:** `master`. All changes land through pull requests with
  [Conventional Commit](https://www.conventionalcommits.org/) PR titles
  (`feat:`, `fix:`, `docs:`, `chore:`, `feat!:`).
- **No private data:** Never commit real account credentials, private signal
  channel IDs, private brand logos/signing keys, or third-party vendor assets.
- **Independent interoperability:** Refer to third-party brokers and platforms
  nominatively only. Never include proprietary vendor code or binaries.

## Verification before opening a PR

```sh
cargo fmt --all -- --check
cargo test --workspace
```

Releases of the public Rust SDK crates are automated via `release-plz` on
`master`.

## License

By contributing you agree that your contributions are licensed under the
[MIT + NO CLAUDE License (MITNC-1.0)](LICENSE).
