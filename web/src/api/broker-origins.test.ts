import { describe, expect, it } from 'vitest';
import { brokerOriginDecoder, permittedBrokerEndpoint } from './broker-origins';

describe('configured broker origins', () => {
  it('accepts exact secure origins and refuses broad or ambiguous policy', () => {
    for (const origin of ['wss://broker.example', 'wss://broker.example:444', 'wss://[::1]:9443']) expect(brokerOriginDecoder(origin, '')).toBe(origin);
    for (const origin of ['ws://broker.example', 'wss://*.example', 'wss://BROKER.example', 'wss://broker.example/', 'wss://broker.example:443', 'wss://broker.example:0', 'wss://user:password@broker.example', 'wss://broker.example/path', 'wss://broker.example?secret=x']) expect(() => brokerOriginDecoder(origin, '')).toThrow();
  });
  it('requires configured exact origin before any connection can open', () => {
    const configured = ['wss://broker.example:444'];
    expect(permittedBrokerEndpoint('wss://broker.example:444/socket', configured)).toBe('wss://broker.example:444/socket');
    for (const endpoint of ['wss://broker.example/socket', 'wss://other.example:444/socket', 'wss://broker.example:444/socket#fragment', 'wss://user:secret@broker.example:444/socket', 'ws://broker.example:444/socket']) expect(() => permittedBrokerEndpoint(endpoint, configured)).toThrow();
    expect(() => permittedBrokerEndpoint('wss://broker.example:444/socket', [])).toThrow();
    expect(() => permittedBrokerEndpoint('wss://broker.example:444/socket', [...configured, ...configured])).toThrow();
  });
});
