# Desktop apps

One app for each system, each built with that system's own controls. There is no
web page inside any of them. All three use the same Rust engine through
`crates/talyon-desktop-ffi`, so rules, sizing and orders behave the same everywhere.

| System | Built with | How it reaches the engine | Build script |
| :--- | :--- | :--- | :--- |
| **Windows** | WinUI 3, .NET 9 and the Windows App SDK 1.6. Release builds are compiled ahead of time. | `gd_desktop_ffi.dll`, through `windows/Native/GdDesktopBridge.cs` | `windows/build-windows.ps1`, or `windows/build-all.ps1` for the .exe and .msi installers |
| **macOS** | SwiftUI | the C header `crates/talyon-desktop-ffi/include/gd_desktop.h` | `macos/scripts/build-macos.sh` |
| **Linux** | GTK 4 and Libadwaita, behind the `native-gtk` feature | the Rust crate directly | `linux/packaging/build-linux.sh` |

## Windows

- `Core/` holds the logic: accounts, orders, settings, the menu, what the chart draws. It has no user interface in it, and `tests/` tests it.
- `Pages/` and `Controls/` are what is on screen. `Services/` talks to the engine and the hub.
- The chart is the app's own control, `Controls/PriceChart`.
- MT5 passwords are kept in files that only the same Windows user on the same PC can open (`Core/Secrets.cs`).
- The `Assets` folder, with the heading font and its licence, has to ship beside the app.

Run the tests from `desktop/windows/tests`:

```powershell
dotnet test
```

`build-all.ps1` lists what it needs at the top. Run one heavy build at a time.

## macOS

Needs macOS 14 or later. The Mac app and the iPhone app are built from the same Swift code:

- `../ios/DeskKit` holds the logic: accounts, orders, rules, settings, strategies, what the chart draws. It has no user interface in it, and `../ios/DeskKitTests` tests it.
- `../ios/GoldDesk` holds the pages, the chart and the settings. `GoldDesk/Platform` is where the two systems differ.
- `macos/Sources` holds only what is the Mac's own: the windows, the sidebar, the menus and their keys, the mouse on the chart, Touch ID, the updater and the AI window.

So a change to a page or a rule in `../ios` changes both apps. Build both before you ship either.

What the Mac adds:

- More than one window. Each has its own page and chart, and the crosshair can be linked between charts.
- Arming asks for Touch ID, an Apple Watch or the Mac's password (`macos/Sources/TouchIDGate.swift`).
- MT5 passwords are kept in the Mac's keychain (`../ios/GoldDesk/Platform/Keychain.swift`).
- "Ask your computer's AI" uses an AI program already installed on the Mac. It sees the account only when the trader turns that on. It can draft an order, which opens as an order to check. It never sends one.

`macos/project.yml` describes the project for XcodeGen. New files in the folders above are picked up by themselves. On a Mac with Xcode, XcodeGen and Rust:

```bash
bash desktop/macos/scripts/build-macos.sh
cd desktop/macos && xcodebuild test -project KedgeDesktop.xcodeproj -scheme KedgeDesktop -destination "platform=macOS"
```

The app has no icon of its own here. A brand folder can bring one: `app.icns`, or a square `app-icon.png` of 1024 pixels that the build script turns into one.

## Linux

Without `native-gtk` the crate still builds and its tests run, but it has no window.
To build the app, install the GTK 4 and Libadwaita development packages, then:

```bash
cargo build --release --features native-gtk
```

## Brands

The code here carries no brand's private details. A brand is a folder of its own,
handed to the build script (`-BrandDir` on Windows, `--brand-dir` on Linux and
macOS). This check fails if private brand details or disallowed wording get in:

```bash
python desktop/open-core/audit_open_core.py
```
