# Code signing, by platform

Checked 29 Nov 2026. What is set up, what a trusted signature needs, and what
only the owner can do (accounts are tied to a person or a company).

| Platform | Set up now | Trusted for everyone? | Still needed |
|---|---|---|---|
| Android | Release key (the `7aab0f58…15df` key); every APK is signed | Yes: Android trusts the app's own key and refuses updates signed by another | Nothing |
| Linux | GPG key on the server; the APT and RPM repositories are signed; public key at `/pkg/gpg.asc` | Yes, once a user adds the key (the install script does) | Real packages of the native app (today's are launchers) |
| Windows, Microsoft Store | `desktop/windows/build-msix.ps1` builds the Store package | Yes: the Store signs it, free | A Store developer account (free for an individual), then the app's identity values |
| Windows, direct download | `.exe` and `.msi` signed with a self-signed certificate (`signing/setup-signing.ps1`) | No: "Unknown publisher" until Windows trusts the certificate | A certificate from a public authority, which costs money |
| macOS | Nothing: no Mac here to build or sign on | No | Apple Developer Program (99 USD a year) and a Mac |
| iOS | Nothing | No | The same Apple membership; iOS cannot be distributed without it |

## Windows

### Free and trusted: the Microsoft Store

1. Register as an individual developer from the Store's "Get started for free"
   page. Registration has been free for individuals since September 2025; the
   older sign-up pages still show a 19 USD fee, so start from that page.
2. In Partner Center, reserve the app name and open Product identity. It shows
   three values: Package/Identity/Name, Package/Identity/Publisher (starts
   `CN=`), and the publisher display name.
3. Build and package:

   ```powershell
   pwsh desktop\windows\build-all.ps1
   pwsh desktop\windows\build-msix.ps1 -SourceDir desktop\windows\publish\win-x64-kedge `
       -IdentityName "<Name>" -Publisher "<CN=...>" -PublisherDisplayName "<display name>"
   ```

4. Upload `desktop\windows\dist\Talyon-<version>-x64.msix` unsigned.
   The Store signs it.

To try the package on this PC first, add `-TestSign`.

### Direct download (`.exe`, `.msi`)

`build-all.ps1` signs the app and both installers with the certificate from
`signing\setup-signing.ps1` and timestamps them. That proves the files have not
been altered, but Windows shows "Unknown publisher" because nobody vouches for a
self-signed certificate. The ways to remove the warning all cost money:

- A code-signing certificate from a public authority.
- Microsoft's Artifact Signing service: paid, and in the UK open to registered
  companies only, not individuals (as reported in January 2026).

Both scripts accept any certificate in the Windows store through
`WIN_SIGN_THUMBPRINT`, so a bought certificate works with no script changes.

## macOS and iOS

Apple offers no free route. A Developer ID certificate and notarisation both
need the paid Apple Developer Program, and building needs a Mac. Until then a
macOS build can only be signed ad hoc, and its first launch needs right-click,
Open. iOS apps cannot be given to other people at all without the membership.

## Linux

Done: `deploy/linux/publish_repos.sh` keeps a GPG key on the server and signs
the repository metadata. Nothing to buy.

## Android

Done: release builds are signed with the project's key. Keep the keystore backed
up; a lost key means no more updates to installed apps.
