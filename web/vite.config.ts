import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import type {Plugin} from 'vite';

function iwaBuildMetadata(): Plugin {
  let hubOrigin: string | undefined;
  return {
    name: 'iwa-build-metadata',
    configResolved(config) {
      hubOrigin = config.env.VITE_HUB_ORIGIN;
      if (!hubOrigin) return;
      const url = new URL(hubOrigin);
      if (url.protocol !== 'https:' || url.origin !== hubOrigin || url.port === '0' || !/^[a-zA-Z0-9.:[\]-]+$/.test(url.hostname) || url.username || url.password) {
        throw new Error('VITE_HUB_ORIGIN must be an exact HTTPS origin.');
      }
    },
    generateBundle() {
      if (hubOrigin) this.emitFile({type: 'asset', fileName: '.iwa/build.json', source: JSON.stringify({hubOrigin})});
    },
  };
}

// The same policy gd-hub sends with the built site (src/api/site.rs), so
// `npm run preview` fails the same way production would.
const CONTENT_SECURITY_POLICY =
  "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; " +
  "font-src 'self'; connect-src 'self' ws://127.0.0.1:* ws://localhost:* ws://[::1]:* wss://127.0.0.1:* wss://localhost:* wss://[::1]:*; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

// Development only: the hub the dev server forwards /v1 to. A local hub by
// default; never point this at a live server with real members.
const hub = process.env.GD_HUB_URL ?? "http://127.0.0.1:8795";

export default defineConfig({
  plugins: [react(), iwaBuildMetadata()],
  build: {
    outDir: "dist",
    sourcemap: false,
    // The preload helper is inlined in a script tag otherwise.
    modulePreload: { polyfill: false },
    assetsInlineLimit: 0,
    manifest: true,
    // Package local codecs and read runtimes without enabling a trading UI provider.
    rolldownOptions: {
      input: { app: 'index.html', 'browser-engines': 'src/wasm/engines.ts', 'browser-runtimes': 'src/wasm/runtimes.ts', 'browser-policy': 'src/wasm/policy.ts', 'browser-preflight': 'src/wasm/preflight.ts', 'browser-studies': 'src/wasm/studies.ts', 'browser-markup': 'src/wasm/markup.ts', 'browser-ledger-verification': 'src/wasm/ledger-verification.ts' },
      preserveEntrySignatures: 'strict',
    },
  },
  server: {
    proxy: { "/v1": { target: hub, changeOrigin: true } },
  },
  preview: {
    headers: { "Content-Security-Policy": CONTENT_SECURITY_POLICY },
    proxy: { "/v1": { target: hub, changeOrigin: true } },
  },
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.{ts,tsx}"],
    restoreMocks: true,
    setupFiles: ["src/test/slow-machine.ts"],
    // Whole screens on a machine busy with builds take longer than the default 5 s.
    testTimeout: 30_000,
    // Threads start faster than processes on a busy machine.
    pool: "threads",
    maxWorkers: 2,
  },
});
