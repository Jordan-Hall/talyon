export interface ProfileUpload {
  readonly server: string;
  readonly broker: string;
  readonly address: string;
  readonly client_build: number;
  readonly server_build: number;
  readonly environment: string;
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function parseProfileUpload(value: unknown): ProfileUpload {
  if (!isObject(value)) throw new Error('The profile must be a JSON object.');
  const source = 'profile' in value ? value.profile : value;
  if (!isObject(source)) throw new Error('Invalid exported profile bundle.');
  const account = source.account;
  const server = 'profile' in value ? isObject(account) ? account.server : null : value.server;
  const broker = 'broker' in value ? value.broker : '';
  const address = typeof value.address === 'string' ? value.address.trim() : '';
  const environment = source.environment;
  if (typeof server !== 'string' || !server || server.length > 127 || /[\u0000-\u001f\u007f-\u009f]/u.test(server)
    || typeof broker !== 'string' || source.client_build !== 6182 || typeof source.server_build !== 'number'
    || !Number.isInteger(source.server_build) || source.server_build < 1 || source.server_build > 65535
    || typeof environment !== 'string' || new TextEncoder().encode(environment).length < 1 || new TextEncoder().encode(environment).length > 16384
    || !address || address.length > 1024 || !address.split(',').every(part => {
      const trimmed = part.trim();
      const colon = trimmed.lastIndexOf(':');
      const portText = trimmed.slice(colon + 1);
      const port = Number(portText);
      return colon > 0 && /^[a-zA-Z0-9.\-[\]:]+$/u.test(trimmed.slice(0, colon)) && /^\d+$/u.test(portText) && port >= 1 && port <= 65535;
    })) throw new Error('Invalid broker profile server, address, builds or environment.');
  return {server, broker, address, client_build: 6182, server_build: source.server_build, environment};
}

export async function readProfileUpload(file: Pick<File, 'size' | 'arrayBuffer'>): Promise<ProfileUpload> {
  if (file.size < 1 || file.size > 65536) throw new Error('Choose a JSON profile of at most 64 KiB.');
  let value: unknown;
  try { value = JSON.parse(new TextDecoder('utf-8', {fatal: true}).decode(await file.arrayBuffer())); }
  catch { throw new Error('The file must contain valid UTF-8 JSON.'); }
  return parseProfileUpload(value);
}
