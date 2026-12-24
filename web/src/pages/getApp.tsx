// Downloads & install hub: Android APK (from the hub's live update feed),
// native desktop apps (Windows, macOS, Linux), and browser trading desk access.

import { useState } from "react";

import { siteOf, type AppRelease, type BrandSite } from "../api/types";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { brandUrls } from "../brand/urls";
import { ErrorNote, Loading, Page, useLoad } from "../ui/ui";

export type PlatformId = "android" | "windows" | "macos" | "linux" | "ios" | "other";
export type DesktopOsId = "windows" | "macos" | "linux";

export interface DesktopPlatform {
  id: DesktopOsId;
  name: string;
  shortBenefit: string;
  does: string;
  security: string;
  requirements: string;
  summary: string;
  outputLabel: string;
}

// What is published today starts the website in a browser window. These words say so until a
// native desktop build is what the links really download.
export const DESKTOP_PLATFORMS: DesktopPlatform[] = [
  {
    id: "windows",
    name: "Windows",
    shortBenefit: "Live charts from your own MT5 account",
    does: "Search for your broker, pick its server and log in. Connected accounts are view only here",
    security: "Windows may warn about an unknown publisher. Updates are checked against their SHA-256",
    requirements: "Windows 10 or 11 (64-bit)",
    summary: "The {brand} desktop app. It connects straight to your MetaTrader 5 broker.",
    outputLabel: "{brand} for Windows (.exe)",
  },
  {
    id: "macos",
    name: "macOS",
    shortBenefit: "Live charts from your own MT5 account",
    does: "Search for your broker, pick its server and log in. Connected accounts are view only here",
    security: "Not notarised by Apple. Your sign-in is kept in the Keychain. Updates are checked against their SHA-256",
    requirements: "macOS 14 or newer, on Apple silicon or Intel",
    summary: "The {brand} desktop app. It connects straight to your MetaTrader 5 broker.",
    outputLabel: "{brand} for macOS",
  },
  {
    id: "linux",
    name: "Linux",
    shortBenefit: "Live charts from your own MT5 account",
    does: "Search for your broker, pick its server and log in. Connected accounts are view only here",
    security: "The APT and RPM repositories are signed. The Arch package is not",
    requirements: "Ubuntu 24.04, Debian 13, Fedora 40, Arch, or newer (64-bit)",
    summary: "The {brand} desktop app. It connects straight to your MetaTrader 5 broker.",
    outputLabel: "{brand} for Linux (APT / DNF / Pacman)",
  },
];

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

function initialDesktopOs(detected: PlatformId): DesktopOsId {
  if (typeof window !== "undefined") {
    const param = new URLSearchParams(window.location.search).get("os");
    if (param === "windows" || param === "macos" || param === "linux") return param;
  }
  if (detected === "windows" || detected === "macos" || detected === "linux") return detected;
  return "windows";
}

function AndroidRelease({
  release,
  href,
  site,
}: {
  site: BrandSite;
  release: AppRelease | null;
  href: string;
}) {
  const size = release ? sizeLabel(release.size) : null;
  return (
    <div className="install-split card">
      <div className="install-split-copy">
        <span className="eyebrow">{site.name} · Android</span>
        <h2 className="card-title">
          {release ? (
            <>
              Version {release.version_name}
              {size && <span className="muted"> · {size}</span>}
            </>
          ) : (
            `${site.name} for Android`
          )}
        </h2>
        <p className="muted small">
          {site.signal_free ? "No signal channels included. " : ""}Live charts across markets, a free
          demo desk and automatic updates.
        </p>
        <div className="platform-actions">
          <a className="button primary" href={href} download>
            Download {site.name} (Android)
          </a>
        </div>
        <h3>Installing on Android</h3>
        <ol className="steps">
          <li>Tap the button above and open the downloaded file on your phone.</li>
          <li>If Android asks, allow your browser to install apps.</li>
          <li>Start practising anonymously right away — or sign in whenever you are ready.</li>
        </ol>
        <p className="muted small">
          The app tells you when there is an update and asks before installing it.
        </p>
      </div>
      <figure className="phone-frame install-preview">
        <img
          src="/screens/chart-zones.webp"
          alt="Mobile chart view with live levels and quick order bar"
          width={720}
          height={1435}
          loading="lazy"
        />
      </figure>
    </div>
  );
}

type LinuxTab = "quick" | "apt" | "dnf" | "arch";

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

interface DesktopManifest {
  version: string;
  publisher?: string;
  size?: number;
  url: string;
  release_notes?: string;
}

function DesktopApps({ initialOs, site, pkg, files }: {
  initialOs: DesktopOsId;
  site: BrandSite;
  pkg: string;
  files: string;
}) {
  const origin = window.location.origin;
  const commands = linuxCommands(origin, pkg);
  const named = (text: string) => text.replaceAll("{brand}", site.name);
  const [selected, setSelected] = useState<DesktopOsId>(initialOs);
  const [linuxTab, setLinuxTab] = useState<LinuxTab>("quick");
  const [copied, setCopied] = useState(false);
  const [winRelease] = useLoad(
    async (): Promise<DesktopManifest | null> => {
      try {
        const r = await fetch("/pkg/windows/latest.json", {
          cache: "no-store",
        });
        if (r.ok) return (await r.json()) as DesktopManifest;
      } catch {
        // fallback to static installer URL below
      }
      return null;
    },
    [],
  );
  const current = DESKTOP_PLATFORMS.find((p) => p.id === selected) ?? DESKTOP_PLATFORMS[0]!;
  const winManifest = winRelease.state === "ready" ? winRelease.value : null;
  const winSize = winManifest?.size ? sizeLabel(winManifest.size) : null;

  const copyCmd = (text: string) => {
    void navigator.clipboard?.writeText(text).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    });
  };

  return (
    <section className="card desktop-install-section" aria-labelledby="desktop-apps-title">
      <span className="eyebrow">{site.name} · Desktop</span>
      <h2 id="desktop-apps-title" className="card-title">
        Windows, macOS &amp; Linux
      </h2>
      <p className="muted small">
        Live charts from your own MetaTrader 5 account, in a desktop app.
      </p>

      <div className="segmented os-tabs" role="tablist" aria-label="Desktop operating system">
        {DESKTOP_PLATFORMS.map((p) => (
          <button
            key={p.id}
            type="button"
            role="tab"
            aria-selected={selected === p.id}
            aria-pressed={selected === p.id}
            onClick={() => setSelected(p.id)}
          >
            {p.name}
          </button>
        ))}
      </div>

      <div className="desktop-panel" role="tabpanel">
        <p>{named(current.summary)}</p>
        <dl className="desktop-specs">
          <div>
            <dt>What it does</dt>
            <dd>{named(current.does)}</dd>
          </div>
          <div>
            <dt>Security</dt>
            <dd>{named(current.security)}</dd>
          </div>
          <div>
            <dt>Works on</dt>
            <dd>{named(current.requirements)}</dd>
          </div>
        </dl>

        {selected === "linux" ? (
          <div className="desktop-install-box">
            <strong>Linux packages</strong>
            <p className="muted small">
              Updates arrive with your normal system update.
            </p>
            <div className="segmented os-tabs" role="tablist" aria-label="Linux package manager">
              {(
                [
                  ["quick", "1-Line Auto"],
                  ["apt", "Ubuntu / Debian (APT)"],
                  ["dnf", "Fedora / RHEL (DNF)"],
                  ["arch", "Arch (Pacman)"],
                ] as const
              ).map(([id, lbl]) => (
                <button
                  key={id}
                  type="button"
                  role="tab"
                  aria-selected={linuxTab === id}
                  aria-pressed={linuxTab === id}
                  onClick={() => setLinuxTab(id)}
                >
                  {lbl}
                </button>
              ))}
            </div>
            <pre className="code-block">
              <code>{commands[linuxTab]}</code>
            </pre>
            <div className="platform-actions">
              <button
                type="button"
                className="button primary"
                onClick={() => copyCmd(commands[linuxTab])}
              >
                {copied ? "Copied!" : "Copy Install Command"}
              </button>
            </div>
          </div>
        ) : selected === "windows" ? (
          <div className="desktop-install-box">
            <strong>
              {site.name} Installer for Windows
              {winManifest?.version ? ` (v${winManifest.version}${winSize ? ` · ${winSize}` : ""})` : ""}
            </strong>
            <p className="muted small">
              Double-click to install. When it starts it checks for an update and asks before
              installing it.
            </p>
            <div className="platform-actions">
              <a
                className="button primary"
                href={
                  winManifest?.url ||
                  `/pkg/windows/${files}-Setup-x64.exe`
                }
                download
              >
                Download Windows Installer (.exe)
              </a>
              <a
                className="button"
                href={`/pkg/winget/${files}.yaml`}
                download
              >
                Winget Manifest
              </a>
            </div>
            <ol className="steps">
              <li>Download and double-click <code>{files}-Setup-x64.exe</code>.</li>
              <li>Follow the quick setup wizard to add Start Menu &amp; Desktop shortcuts.</li>
              <li>Launch <strong>{site.name}</strong> from the Start Menu.</li>
            </ol>
          </div>
        ) : (
          <div className="desktop-install-box">
            <strong>{site.name} for macOS</strong>
            <p className="muted small">
              Paste this into Terminal to install and open it. If you download the .zip instead,
              macOS blocks the first start: allow it in System Settings, under Privacy &amp; Security,
              with Open Anyway.
            </p>
            <pre className="code-block">
              <code>{`curl -fsSL ${origin}/pkg/install-macos.sh | sh`}</code>
            </pre>
            <div className="platform-actions">
              <a
                className="button primary"
                href={`/pkg/macos/${files}-macOS.zip`}
                download
              >
                Download for macOS (.zip)
              </a>
              <button
                type="button"
                className="button"
                onClick={() =>
                  copyCmd(`curl -fsSL ${origin}/pkg/install-macos.sh | sh`)
                }
              >
                {copied ? "Copied!" : "Copy Mac Command"}
              </button>
              <a
                className="button"
                href={`/pkg/homebrew/${pkg}.rb`}
                download
              >
                Homebrew Formula
              </a>
            </div>
          </div>
        )}
      </div>
    </section>
  );
}

export function GetAppPage() {
  const { hub, user, brand } = useApp();
  const site = siteOf(brand);
  const [release] = useLoad(
    async (): Promise<{ app: AppRelease | null; href: string }> => {
      // A brand may offer another feed's app; its own is the one to fall back to.
      if (site.app !== brand.id) {
        try {
          const r = await fetch(`/v1/app/${site.app}/latest.json`, { cache: "no-store" });
          if (r.ok) {
            return { app: (await r.json()) as AppRelease, href: `/v1/app/${site.app}/app.apk` };
          }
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
  const detected = detectPlatform(typeof navigator === "undefined" ? "" : navigator.userAgent);
  const initialOs = initialDesktopOs(detected);

  return (
    <Page
      title={`Download ${site.name}`}
      intro={`Install ${site.name} on your phone${site.package ? " or computer" : ""}, or start practising in your browser.`}
    >
      {release.state === "loading" && <Loading what="the Android release" />}
      {release.state === "failed" && <ErrorNote message={release.message} />}
      {release.state === "ready" && (
        <AndroidRelease release={release.value.app} href={release.value.href} site={site} />
      )}

      {site.package && site.package_files && (
        <DesktopApps initialOs={initialOs} site={site} pkg={site.package} files={site.package_files} />
      )}

      <div className="download-footer-grid">
        <div className="card">
          <h2 className="card-title">Live Charts &amp; Paper Desk</h2>
          <p className="muted small">
            Open live multi-asset charts and practise anonymously with zero sign-up straight in
            Chrome, Safari, Edge, or Firefox — feels just like the mobile app on your phone.
          </p>
          <div className="platform-actions">
            <Link className="button primary" to={user ? "/trade" : "/chart"}>
              {user ? "Open Trading Desk" : "Open Live Charts"}
            </Link>
            <Link className="button" to="/paper">
              Free Paper Desk
            </Link>
          </div>
        </div>
        {site.training && (
        <div className="card">
          <h2 className="card-title">Training Academy</h2>
          <p className="muted small">
            Start with our Risk &amp; Readiness foundation and work through all 9 structured
            courses with Read or Audio Listen mode.
          </p>
          <div className="platform-actions">
            <a
              className="button"
              href={brandUrls().training}
              target="_blank"
              rel="noreferrer"
            >
              Open Training Academy ↗
            </a>
          </div>
        </div>
        )}
      </div>
    </Page>
  );
}
