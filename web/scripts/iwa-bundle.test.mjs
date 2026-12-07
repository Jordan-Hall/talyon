import {test} from 'node:test';
import assert from 'node:assert/strict';
import {generateKeyPairSync} from 'node:crypto';
import {SignedWebBundle} from 'wbn-sign';
import {createIwaBundle, verifyIwaBundle} from './iwa-bundle.mjs';

const keys = generateKeyPairSync('ed25519');
const resources = [
  {path: '/', contentType: 'text/html', body: Buffer.from('<html><body>local terminal</body></html>')},
  {path: '/icon.svg', contentType: 'image/svg+xml', body: Buffer.from('<svg xmlns="http://www.w3.org/2000/svg"/>')},
  {path: '/engine.wasm', contentType: 'application/wasm', body: Uint8Array.of(0,97,115,109,1,0,0,0)},
];
const options = {privateKey: keys.privateKey, version: '0.1.0', name: 'Gold Desk', resources, iconPath: '/icon.svg'};

test('signed bundle contains manifest and verifies against its independent public key', async () => {
  const bundle = await createIwaBundle(options);
  assert.equal(bundle.resourceCount, 4);
  assert.match(bundle.origin, /^isolated-app:\/\//);
  assert.deepEqual(bundle.manifest.permissions_policy['direct-sockets'], ['self']);
  await verifyIwaBundle(bundle.bytes, keys.publicKey);
});

test('modified resource bytes and another signing identity are rejected', async () => {
  const {bytes} = await createIwaBundle(options);
  const tampered = Buffer.from(bytes);
  const index = tampered.indexOf(Buffer.from('local terminal'));
  assert.ok(index > 0);
  tampered[index] ^= 1;
  await assert.rejects(verifyIwaBundle(tampered, keys.publicKey), /signature/i);
  await assert.rejects(verifyIwaBundle(bytes, generateKeyPairSync('ed25519').publicKey), /identity/i);
});

test('ambiguous resources and invalid versions cannot be signed', async () => {
  for (const path of ['/../secret', '//other/app', '/x?token=secret', '/engine.wasm']) {
    await assert.rejects(createIwaBundle({...options, resources: [...resources, {...resources[0], path}]}), /path/);
  }
  await assert.rejects(createIwaBundle({...options, version: '0.1.0-beta'}), /version/);
});

test('modified original key attributes and signature bytes cannot pass reconstructed verification', async () => {
  const {bytes} = await createIwaBundle(options);
  for (const kind of ['key', 'signature']) {
    const parsed = SignedWebBundle.fromBytes(bytes);
    const signature = parsed.getIntegrityBlock().getSignatureStack()[0];
    if (kind === 'key') signature.signatureAttributes.ed25519PublicKey[0] ^= 1;
    else signature.signature[0] ^= 1;
    await assert.rejects(verifyIwaBundle(parsed.getSignedWebBundleBytes(), keys.publicKey), /identity|signature/i);
  }
});
