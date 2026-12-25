import {createPrivateKey, generateKeyPairSync} from 'node:crypto';
import {readFile, readdir, lstat, realpath, mkdir, writeFile} from 'node:fs/promises';
import {resolve, relative, extname, dirname, sep, isAbsolute} from 'node:path';
import {parseArgs} from 'node:util';
import {createIwaBundle} from './iwa-bundle.mjs';

const {values} = parseArgs({options: {
  dist: {type: 'string', default: 'dist'}, output: {type: 'string'},
  version: {type: 'string'}, name: {type: 'string'}, icon: {type: 'string'},
  key: {type: 'string'}, 'dev-key': {type: 'boolean', default: false},
}});
if (!values.output || !values.version || !values.name || !values.icon || Boolean(values.key) === values['dev-key']) {
  throw new Error('Supply --output, --version, --name, --icon and exactly one of --key or --dev-key.');
}
const root = await realpath(resolve(values.dist));
let hubOrigin;
if (!values['dev-key']) {
  const metadata = JSON.parse(await readFile(resolve(root, '.iwa/build.json'), 'utf8'));
  const hub = new URL(metadata.hubOrigin);
  if (hub.protocol !== 'https:' || hub.origin !== metadata.hubOrigin || hub.port === '0' || !/^[a-zA-Z0-9.:[\]-]+$/.test(hub.hostname) || hub.username || hub.password) throw new Error('The release build requires an exact HTTPS Hub origin.');
  hubOrigin = hub.origin;
}
function insideRoot(path) {
  const local = relative(root, path);
  return local === '' || (local !== '..' && !local.startsWith('..' + sep) && !isAbsolute(local));
}
const mime = new Map([
  ['.html','text/html'], ['.js','text/javascript'], ['.mjs','text/javascript'], ['.css','text/css'], ['.wasm','application/wasm'],
  ['.svg','image/svg+xml'], ['.png','image/png'], ['.jpg','image/jpeg'], ['.jpeg','image/jpeg'],
  ['.webp','image/webp'], ['.ico','image/x-icon'], ['.woff2','font/woff2'], ['.woff','font/woff'],
  ['.json','application/json'], ['.webmanifest','application/manifest+json'], ['.txt','text/plain'], ['.mp4','video/mp4'],
]);
const resources = [];
async function collect(directory) {
  for (const entry of await readdir(directory, {withFileTypes: true})) {
    if (entry.name.startsWith('.')) continue;
    const path = resolve(directory, entry.name);
    const stat = await lstat(path);
    const canonical = await realpath(path);
    if (stat.isSymbolicLink() || !insideRoot(canonical) || canonical !== path) throw new Error('Links and escaped resources cannot be packaged.');
    if (stat.isDirectory()) {
      // Skip large public marketing media folders when packaging the installed trading app.
      if (directory === root && entry.name === 'benchmarks') continue;
      await collect(path);
      continue;
    }
    if (!stat.isFile() || stat.size > 64 * 1024 * 1024) throw new Error('Invalid public resource.');
    const contentType = mime.get(extname(entry.name).toLowerCase());
    if (!contentType) throw new Error('Unsupported public file type: ' + extname(entry.name));
    const urlPath = '/' + relative(root, path).replaceAll('\\', '/');
    resources.push({path: urlPath === '/index.html' ? '/' : urlPath, contentType, body: await readFile(path)});
    if (resources.length > 10000) throw new Error('Too many public resources.');
  }
}
await collect(root);
const privateKey = values['dev-key'] ? generateKeyPairSync('ed25519').privateKey : createPrivateKey({
  key: await readFile(resolve(values.key)), passphrase: process.env.IWA_KEY_PASSPHRASE,
});
const bundle = await createIwaBundle({privateKey, version: values.version, name: values.name, resources, iconPath: values.icon});
const output = resolve(values.output);
if (insideRoot(output)) throw new Error('Output must be outside the public dist directory.');
await mkdir(dirname(output), {recursive: true});
await writeFile(output, bundle.bytes, {flag: 'wx'});
console.log(JSON.stringify({output, origin: bundle.origin, resources: bundle.resourceCount, bytes: bundle.bytes.length,
  identity: values['dev-key'] ? 'ephemeral-development-only' : 'explicit-signing-key',
  hubOrigin: hubOrigin ?? 'not-verified',
  installation: 'not-verified', tradingExecution: 'not-verified'}));
