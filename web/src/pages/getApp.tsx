// Get the app: Android from the hub's own release feed, the Windows and Linux
// apps, the Mac launcher (the website in its own window), and what an iPhone
// can do today.

import { useState, type ReactNode } from "react";

import { siteOf, type AppRelease } from "../api/types";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { isHouse } from "../brand/house";
import { MiniCandles } from "../site/candles";
import { fileStem, isLinuxApp, useDesktop, type DesktopManifest } from "../site/downloads";
import { Handset, SitePage } from "../site/SitePage";
import phoneChart from "../site/img/phone-chart.webp";
import phoneTrades from "../site/img/phone-trades.webp";
import { ErrorNote, Loading, useLoad } from "../ui/ui";

export type PlatformId = "android" | "windows" | "macos" | "linux" | "ios" | "other";
type Device = Exclude<PlatformId, "other">;

export function detectPlatform(userAgent: string): PlatformId {
  const ua = userAgent.toLowerCase();
  if (/android/.test(ua)) return "android";
  if (/iphone|ipad|ipod/.test(ua)) return "ios";
  if (/windows nt|win64|wow64/.test(ua)) return "windows";
  if (/macintosh|mac os x/.test(ua)) return "macos";
  if (/linux|x11/.test(ua)) return "linux";
  return "other";
}

export function sizeLabel(bytes: number): string | null {
  if (!(bytes > 0)) return null;
  return `${(bytes / 1_000_000).toFixed(bytes >= 10_000_000 ? 0 : 1)} MB`;
}

const version = (name: string, bytes: number | undefined) => {
  const size = bytes ? sizeLabel(bytes) : null;
  return `Version ${name}${size ? `, ${size}` : ""}`;
};

type LinuxTab = "quick" | "apt" | "dnf" | "arch";
const LINUX_TABS: [LinuxTab, string][] = [
  ["quick", "One line"],
  ["apt", "Ubuntu and Debian"],
  ["dnf", "Fedora"],
  ["arch", "Arch"],
];

/** "trading-field-guide" as "TradingFieldGuide". */
const words = (pkg: string) => pkg.split("-").map((w) => w.charAt(0).toUpperCase() + w.slice(1)).join("");

/** The name the packages were built under, when it is not the site's name now. */
export function earlierName(files: string, name: string): string | null {
  const plain = (s: string) => s.toLowerCase().replace(/[^a-z0-9]/g, "");
  return plain(files) === plain(name) ? null : files.replace(/([a-z0-9])([A-Z])/g, "$1 $2");
}

/** The commands for this brand's own packages, from the domain the page came from. */
export function linuxCommands(origin: string, pkg: string): Record<LinuxTab, string> {
  return {
    quick: `curl -fsSL ${origin}/pkg/install.sh | sh`,
    apt: [
      `sudo mkdir -p /etc/apt/keyrings`,
      `curl -fsSL ${origin}/pkg/gpg.asc | sudo tee /etc/apt/keyrings/${pkg}.asc >/dev/null`,
      `echo "deb [arch=amd64 signed-by=/etc/apt/keyrings/${pkg}.asc] ${origin}/pkg/apt stable main" | sudo tee /etc/apt/sources.list.d/${pkg}.list >/dev/null`,
      `sudo apt update && sudo apt install -y ${pkg}`,
    ].join("\n"),
    dnf: [
      `curl -fsSL ${origin}/pkg/rpm/${pkg}.repo | sudo tee /etc/yum.repos.d/${pkg}.repo >/dev/null`,
      `sudo dnf install -y ${pkg}`,
    ].join("\n"),
    arch: [
      `printf '\\n[${pkg}]\\nSigLevel = Optional TrustAll\\nServer = ${origin}/pkg/arch/\$arch\\n' | sudo tee -a /etc/pacman.conf >/dev/null`,
      `sudo pacman -Sy --noconfirm ${pkg}`,
    ].join("\n"),
  };
}

function Command({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  const copy = () => {
    void navigator.clipboard?.writeText(text).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    });
  };
  return (
    <>
      <pre className="st-code" tabIndex={0} aria-label="Install command">
        <code>{text}</code>
      </pre>
      <button type="button" className="st-btn" onClick={copy}>
        {copied ? "Copied" : "Copy the command"}
      </button>
    </>
  );
}

function Panel({ title, lead, children, steps }: { title: string; lead: string; children?: ReactNode; steps?: ReactNode }) {
  return (
    <div className={steps ? "st-split is-even" : undefined}>
      <div className="st-stack">
        <h3 className="st-h2 st-h2-small">{title}</h3>
        <p className="st-lead">{lead}</p>
        {children}
      </div>
      {steps}
    </div>
  );
}

function AndroidPanel({ app, href, browser }: { app: AppRelease | null; href: string; browser: ReactNode }) {
  const { brand } = useApp();
  const { name } = siteOf(brand);
  if (!app)
    return (
      <Panel title="No Android app to download yet." lead={`${name} works in Chrome on your phone today. Add it to your home screen to open it like an app.`}>
        {browser}
      </Panel>
    );
  return (
    <Panel
      title="A real app, ready now."
      lead="It connects straight to your broker. It asks before it installs an update."
      steps={
        <ol className="st-steps">
          <li>Tap the button, then open the file you downloaded.</li>
          <li>Android may ask to let your browser install apps. Allow it.</li>
          <li>Practise without an account, or sign in to bring your things across.</li>
        </ol>
      }
    >
      <a className="st-btn" href={href} download>
        Download for Android
      </a>
      <p className="st-s">{version(app.version_name, app.size)}</p>
    </Panel>
  );
}

function WindowsPanel({ files, found }: { files: string; found: DesktopManifest | null }) {
  return (
    <Panel
      title="A real Windows app."
      lead={
        found?.trading
          ? "Search for your MT5 broker, pick its server and log in, straight from your PC. It can place real trades. Tick “View only” when you add an account you just want to watch."
          : "Search for your MT5 broker, pick its server and log in, straight from your PC. Your broker accounts are view only in it for now, so place real trades in the browser or on Android."
      }
      steps={
        <ol className="st-steps">
          <li>Open the file. Windows may warn you, because it doesn’t know the publisher yet.</li>
          <li>Follow the setup to add your shortcuts.</li>
          <li>Start it from the Start Menu. It asks before it installs an update.</li>
        </ol>
      }
    >
      <a className="st-btn" href={found?.url || `/pkg/windows/${files}-Setup-x64.exe`} download>
        Download for Windows
      </a>
      <p className="st-s">
        {found?.version && `${version(found.version, found.size)}. `}Windows 10 or 11, 64-bit.
      </p>
      <p className="st-p">
        Prefer winget?{" "}
        <a href={`/pkg/winget/${files}.yaml`} download>
          Get the manifest
        </a>
        .
      </p>
    </Panel>
  );
}

function MacPanel({ files, pkg, found }: { files: string; pkg: string; found: DesktopManifest | null }) {
  const { brand } = useApp();
  return (
    <Panel
      title={`${siteOf(brand).name} in its own window.`}
      lead="This opens the website in its own window. The full Mac app is being built."
      steps={
        <div className="st-stack">
          <p className="st-p">
            Apple hasn’t checked this download, so macOS may ask you to allow it. It works best with Chrome, Brave or Edge.
          </p>
          <p className="st-p">
            Or install it from Terminal. Prefer Homebrew?{" "}
            <a href={`/pkg/homebrew/${pkg}.rb`} download>
              Get the formula
            </a>
            .
          </p>
          <Command text={`curl -fsSL ${window.location.origin}/pkg/install-macos.sh | sh`} />
        </div>
      }
    >
      <a className="st-btn" href={found?.url || `/pkg/macos/${files}-macOS.zip`} download>
        Download for Mac
      </a>
    </Panel>
  );
}

function LinuxPanel({ pkg, found }: { pkg: string; found: DesktopManifest | null }) {
  const real = isLinuxApp(found);
  const [tab, setTab] = useState<LinuxTab>("quick");
  return (
    <Panel
      title={real ? "A real Linux app." : "One line, then it’s in your menu."}
      lead={
        !real
          ? "It opens the website in its own window and updates with the rest of your system. The full Linux app is being built."
          : found?.trading
            ? "It connects to your MT5 broker straight from your PC, can place real trades, and updates with the rest of your system."
            : "It connects to your MT5 broker straight from your PC and updates with the rest of your system. Your broker accounts are view only in it for now, so place real trades in the browser or on Android."
      }
    >
      <div className="st-chips" role="group" aria-label="Your Linux">
        {LINUX_TABS.map(([id, label]) => (
          <button key={id} type="button" aria-pressed={tab === id} onClick={() => setTab(id)}>
            {label}
          </button>
        ))}
      </div>
      <Command key={tab} text={linuxCommands(window.location.origin, pkg)[tab]} />
      {real && (
        <p className="st-s">
          Version {found.version}. Needs a 64-bit Intel or AMD PC with Ubuntu 24.04, Debian 13, Fedora 42 or newer, or an up-to-date Arch or openSUSE. On
          anything older, use the website.
        </p>
      )}
      {tab === "arch" && <p className="st-s">The Arch package isn’t signed. The Ubuntu and Debian one is.</p>}
    </Panel>
  );
}

const ownApp = (found: DesktopManifest | null) => (found?.trading ? "Its own app" : "Its own app. Broker accounts are view only");

const DEVICE_NAMES: Record<Device, string> = {
  android: "Android phone",
  ios: "iPhone or iPad",
  windows: "Windows",
  macos: "Mac",
  linux: "Linux",
};

export function GetAppPage() {
  const { hub, user, brand } = useApp();
  const site = siteOf(brand);
  const { name } = site;
  const pkg = site.package && site.package_files ? { pkg: site.package, files: site.package_files } : null;
  const devices: Device[] = pkg ? ["android", "ios", "windows", "macos", "linux"] : ["android", "ios"];
  const [device, setDevice] = useState<Device>(() => {
    const asked = new URLSearchParams(window.location.search).get("os") ?? detectPlatform(navigator.userAgent);
    return devices.find((d) => d === asked) ?? "android";
  });
  const [release] = useLoad(
    async (): Promise<{ app: AppRelease | null; href: string }> => {
      // A brand may offer another feed's app; its own is the one to fall back to.
      if (site.app !== brand.id) {
        try {
          const r = await fetch(`/v1/app/${site.app}/latest.json`, { cache: "no-store" });
          if (r.ok) return { app: (await r.json()) as AppRelease, href: `/v1/app/${site.app}/app.apk` };
        } catch {
          // fallback below
        }
      }
      return {
        app: await hub.latestApp(brand.id),
        href: brand.id === hub.brand ? hub.appDownloadPath : `/v1/app/${encodeURIComponent(brand.id)}/app.apk`,
      };
    },
    [hub, site.app, brand.id],
  );
  const windows = useDesktop("windows", site.app);
  const linux = useDesktop("linux", site.app);
  const mac = useDesktop(device === "macos" ? device : null, site.app);
  const desktop = device === "windows" ? windows : device === "linux" ? linux : mac;
  const android = release.state === "ready" && release.value.app ? release.value : null;
  // The Android feed says what its app is called; one from before it did was built under the package's name.
  const built =
    device === "android"
      ? android && pkg && (android.app?.app_name || words(pkg.pkg))
      : pkg && (desktop ? fileStem(desktop.url) : pkg.files);
  const earlier = built ? earlierName(built, name) : null;
  const start = user ? "/trade" : "/chart";
  const browser = (
    <Link className="st-btn" to={start}>
      Open it in the browser
    </Link>
  );
  const rows: [string, string, string][] = [
    ["Any browser", `Charts, trading${site.training ? " and training" : ""}, nothing to install`, "Encrypted, through our server, which can’t read it"],
    ...(android ? ([["Android", "Its own app", "Straight from your phone"]] as [string, string, string][]) : []),
    ...(pkg
      ? ([
          ["Windows", ownApp(windows), "Straight from your PC"],
          ...(isLinuxApp(linux)
            ? [
                ["Linux", ownApp(linux), "Straight from your PC"],
                ["Mac", "The website in its own window", "The same way as the browser"],
              ]
            : [["Mac and Linux", "The website in its own window", "The same way as the browser"]]),
        ] as [string, string, string][])
      : []),
    ["iPhone and iPad", "The website", "The same way as the browser"],
  ];

  return (
    <SitePage>
      <section className="st-band">
        <div className="st-wrap">
          <div className="st-stack">
            <h1 className="st-h1">Same rules, whichever screen you’re on.</h1>
            <p className="st-lead">
              Sign in and your charts, rules and accounts come with you. The browser needs no install.
              {android && " Android has its own app, ready now."}
            </p>
            <div className="st-row">
              {android && (
                <a className="st-btn" href={android.href} download>
                  Download for Android
                </a>
              )}
              <Link className={android ? "st-btn2" : "st-btn"} to={start}>
                Open it in the browser
              </Link>
            </div>
          </div>
          <div className="st-hands">
            {isHouse(brand) ? (
              <>
                <Handset eager src={phoneChart} alt="A Bitcoin chart on a phone with sell and buy buttons" />
                <div className="st-wide">
                  <Handset eager src={phoneTrades} alt="Three open trades on a phone, with buttons to move the stop or close" />
                </div>
              </>
            ) : (
              <div className="st-handset" aria-hidden="true">
                <div className="st-drawn st-dark">
                  <div>
                    <strong>XAUUSD</strong>
                    <span>M15</span>
                  </div>
                  <MiniCandles />
                  <div>
                    <span className="st-deal" data-side="sell">
                      ▼ Sell
                    </span>
                    <span className="st-deal">▲ Buy</span>
                  </div>
                </div>
              </div>
            )}
          </div>
        </div>
      </section>

      <section className="st-wrap st-gap st-stack-wide">
        <h2 className="st-h2">What are you holding?</h2>
        <div className="st-chips" role="group" aria-label="Your device">
          {devices.map((d) => (
            <button key={d} type="button" aria-pressed={d === device} onClick={() => setDevice(d)}>
              {DEVICE_NAMES[d]}
            </button>
          ))}
        </div>
        <div className="st-device">
          {device === "android" &&
            (release.state === "ready" ? (
              <AndroidPanel {...release.value} browser={browser} />
            ) : release.state === "failed" ? (
              <ErrorNote message={release.message} />
            ) : (
              <Loading what="the Android release" />
            ))}
          {device === "ios" && (
            <Panel
              title="No iPhone app yet. The browser works today."
              lead={`Open ${name} in Safari and add it to your Home Screen. We’re building the iPhone app and won’t put a date on it until it’s ready.`}
            >
              {browser}
            </Panel>
          )}
          {device === "windows" && pkg && <WindowsPanel files={pkg.files} found={desktop} />}
          {device === "macos" && pkg && <MacPanel {...pkg} found={desktop} />}
          {device === "linux" && pkg && <LinuxPanel pkg={pkg.pkg} found={linux} />}
        </div>
        {earlier && device !== "ios" && (
          <p className="st-p">
            The downloads still have our earlier name on them, so look for <strong>{earlier}</strong> once it’s installed.
          </p>
        )}
      </section>

      <section className="st-wrap st-gap st-end st-stack-wide">
          <h2 className="st-h2">What’s ready on each device</h2>
          <div className="st-table is-rows" tabIndex={0} role="region" aria-label="What’s ready on each device">
            <table>
              <thead>
                <tr>
                  <th scope="col">Device</th>
                  <th scope="col">What you get today</th>
                  <th scope="col">How it reaches your broker</th>
                </tr>
              </thead>
              <tbody>
                {rows.map(([what, gets, how]) => (
                  <tr key={what}>
                    <th scope="row">
                      <strong>{what}</strong>
                    </th>
                    <td data-label="Today">{gets}</td>
                    <td data-label="To your broker">{how}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
      </section>
    </SitePage>
  );
}
