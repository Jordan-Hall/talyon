import {createPublicKey, verify} from 'node:crypto';
import {BundleBuilder, Bundle} from 'wbn';
import {SignedWebBundle, NodeCryptoSigningStrategy, WebBundleId, getRawPublicKey} from 'wbn-sign';

const CSP = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https: wss: blob: data:; require-trusted-types-for 'script'; frame-src 'self' https: blob: data:; img-src 'self' https: blob: data:; media-src 'self' https: blob: data:; font-src 'self' blob: data:; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; frame-ancestors 'self'";

/** Build from explicit public resources; the caller owns filesystem and release policy. */
export async function createIwaBundle({privateKey, version, name, resources, iconPath}) {
  if (privateKey.type !== 'private' || privateKey.asymmetricKeyType !== 'ed25519') throw new Error('An Ed25519 private key is required.');
  if (!/^\d+(?:\.\d+)*$/.test(version)) throw new Error('Invalid IWA version.');
  if (typeof name !== 'string' || !name.trim() || name.length > 100) throw new Error('Invalid app name.');
  if (!Array.isArray(resources) || resources.length === 0 || resources.length > 10000) throw new Error('Invalid resource count.');
  const publicKey = createPublicKey(privateKey);
  const origin = new WebBundleId(publicKey).serializeWithIsolatedWebAppOrigin().replace(/\/$/, '');
  const builder = new BundleBuilder();
  const paths = new Set();
  let totalBytes = 0;
  for (const {path, contentType, body} of resources) {
    if (typeof path !== 'string' || !/^\/(?!\/)/.test(path) || /[?#\\\u0000-\u0020\u007f]/.test(path)
        || new URL(path, origin).pathname !== path || path === '/.well-known/manifest.webmanifest' || paths.has(path)) throw new Error('Invalid or duplicate resource path.');
    if (typeof contentType !== 'string' || !/^[a-z]+\/[a-z0-9.+-]+(?:; charset=utf-8)?$/.test(contentType)) throw new Error('Invalid resource content type.');
    if (!(body instanceof Uint8Array)) throw new Error('Resource bytes are required.');
    totalBytes += body.byteLength;
    if (totalBytes > 256 * 1024 * 1024) throw new Error('Bundle exceeds 256 MiB.');
    paths.add(path);
    builder.addExchange(origin + path, 200, {
      'content-type': contentType,
      'content-security-policy': CSP,
      'cross-origin-opener-policy': 'same-origin',
      'cross-origin-embedder-policy': 'require-corp',
      'cross-origin-resource-policy': 'same-origin',
    }, body);
  }
  if (!paths.has('/') || !resources.some(resource => resource.path === iconPath && resource.contentType === 'image/svg+xml')) throw new Error('Start page and SVG icon must be bundled.');
  const manifest = {name, version, id: '/', start_url: '/', scope: '/', display: 'standalone',
    icons: [{src: iconPath, sizes: 'any', type: 'image/svg+xml', purpose: 'any'}],
    permissions_policy: {'direct-sockets': ['self'], 'cross-origin-isolated': ['self']}};
  builder.addExchange(origin + '/.well-known/manifest.webmanifest', 200, {'content-type': 'application/manifest+json'}, JSON.stringify(manifest));
  const unsignedBytes = builder.createBundle();
  const signed = await SignedWebBundle.fromWebBundle(unsignedBytes, [new NodeCryptoSigningStrategy(privateKey)]);
  const bytes = signed.getSignedWebBundleBytes();
  await verifyIwaBundle(bytes, publicKey);
  const decoded = new Bundle(unsignedBytes);
  if (decoded.urls.length !== paths.size + 1) throw new Error('Bundle resource count mismatch.');
  return {bytes, origin, manifest, resourceCount: decoded.urls.length};
}

/** Verify with an independently trusted key, using the library's canonical signing data. */
export async function verifyIwaBundle(bytes, publicKey) {
  if (publicKey.type !== 'public' || publicKey.asymmetricKeyType !== 'ed25519') throw new Error('An independently trusted Ed25519 public key is required.');
  const parsed = SignedWebBundle.fromBytes(bytes);
  if (!Buffer.from(parsed.getSignedWebBundleBytes()).equals(Buffer.from(bytes))) throw new Error('Noncanonical bundle integrity block.');
  if (parsed.getWebBundleId() !== new WebBundleId(publicKey).serialize()) throw new Error('Bundle identity does not match trusted key.');
  const signatures = parsed.getIntegrityBlock().getSignatureStack();
  if (signatures.length !== 1) throw new Error('Exactly one release signature is required.');
  const attributes = signatures[0].signatureAttributes;
  if (Object.keys(attributes).length !== 1 || !(attributes.ed25519PublicKey instanceof Uint8Array)
      || !Buffer.from(attributes.ed25519PublicKey).equals(Buffer.from(getRawPublicKey(publicKey)))) throw new Error('Signature key attributes do not match the trusted identity.');
  const signature = signatures[0].signature;
  await parsed.addSignature({getPublicKey: async () => publicKey, sign: async (data) => {
    if (!verify(null, data, publicKey, signature)) throw new Error('Bundle signature verification failed.');
    return signature;
  }});
}
