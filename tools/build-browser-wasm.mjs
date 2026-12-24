import { readFileSync, mkdirSync, existsSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { homedir } from 'node:os';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const coreWorkspace = root;

function bindgenFor(directory) {
  const version = readFileSync(join(directory, 'Cargo.lock'), 'utf8')
    .match(/\[\[package\]\]\s+name = "wasm-bindgen"\s+version = "([^"]+)"/)?.[1];
  if (!version) throw new Error('Cargo.lock must pin wasm-bindgen before building browser codecs.');
  const tools = process.env.WASM_TOOLS_DIR ?? join(root, '.audit', 'wasm-tools');
  const local = join(tools, `wasm-bindgen-${version}-x86_64-pc-windows-msvc`, 'wasm-bindgen.exe');
  const bindgen = process.platform === 'win32' && existsSync(local) ? local : process.env.WASM_BINDGEN_BIN ?? 'wasm-bindgen';
  if (run(bindgen, ['--version'], true, directory).trim() !== `wasm-bindgen ${version}`) {
    throw new Error(`Install wasm-bindgen-cli ${version} to match ${directory}, or set WASM_BINDGEN_BIN to that executable.`);
  }
  return bindgen;
}

const cargo = process.env.CARGO_BIN ?? (process.platform === 'win32'
  ? join(process.env.CARGO_HOME ?? join(homedir(), '.cargo'), 'bin', 'cargo.exe') : 'cargo');
const environment = { ...process.env, CARGO_INCREMENTAL: '0' };

function run(command, args, capture = false, cwd = coreWorkspace) {
  const result = spawnSync(command, args, {
    cwd,
    env: environment,
    encoding: 'utf8',
    stdio: capture ? ['ignore', 'pipe', 'pipe'] : 'inherit',
  });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`${command} failed (${result.status}): ${result.stderr ?? ''}`);
  return result.stdout ?? '';
}

const release = process.argv.includes('--release');
const only = process.argv.slice(2).filter(argument => argument !== '--release');
const groups = [
  {
    cwd: coreWorkspace,
    packages: ['talyon-core'],
    modules: [{ crate: 'talyon_core', outName: 'talyon_core' }],
    releaseArgs: ['--release'],
    releaseDir: 'release',
  },
  {
    // The MT5 wire codec, from the patched copy the Rust apps also build with.
    // It has its own lock, so it needs the wasm-bindgen that lock pins.
    cwd: join(root, 'vendor', 'broker-wire-codec'),
    packages: ['broker-wire-codec'],
    modules: [{ crate: 'broker_wire_codec', outName: 'mt5_native' }],
    releaseArgs: ['--release'],
    releaseDir: 'release',
  },
];
const names = groups.flatMap(group => group.modules.map(module => module.outName));
if (only.some(name => !names.includes(name))) {
  throw new Error(`Usage: node tools/build-browser-wasm.mjs [--release] [${names.join('] [')}]`);
}
for (const group of groups.filter(group => !only.length || group.modules.some(module => only.includes(module.outName)))) {
  const bindgen = bindgenFor(group.cwd);
  run(cargo, ['build', '--locked', '--target', 'wasm32-unknown-unknown', '--lib',
    ...group.packages.flatMap(name => ['-p', name]), '--jobs', '1', ...(release ? group.releaseArgs : [])], false, group.cwd);
  const metadata = JSON.parse(run(cargo, ['metadata', '--locked', '--no-deps', '--format-version', '1'], true, group.cwd));
  if (typeof metadata.target_directory !== 'string') throw new Error('Cargo did not return its target directory.');
  for (const { crate, outName } of group.modules) {
    const output = join(root, 'web', 'src', 'wasm', 'generated', outName);
    mkdirSync(output, { recursive: true });
    run(bindgen, [join(metadata.target_directory, 'wasm32-unknown-unknown', release ? group.releaseDir : 'debug', `${crate}.wasm`),
      '--target', 'web', '--out-dir', output, '--out-name', outName, '--ts-typed-array-buffers']);
    for (const file of [`${outName}.js`, `${outName}.d.ts`, `${outName}_bg.wasm`]) {
      if (!existsSync(join(output, file))) throw new Error(`Missing generated browser artifact: ${outName}/${file}`);
    }
    process.stdout.write(`Generated ${outName} browser bindings from Rust ${release ? 'release' : 'debug'} build.\n`);
  }
}
