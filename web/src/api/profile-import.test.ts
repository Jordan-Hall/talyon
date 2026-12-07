import {describe, expect, it} from 'vitest';
import {parseProfileUpload, readProfileUpload} from './profile-import';

const template = {server:'Broker Live',broker:'Broker',address:'broker.test:443',client_build:6182,server_build:6000,environment:'opaque'};
describe('profile import review', () => {
  it('accepts both source formats and discards exported account credentials', () => {
    expect(parseProfileUpload({...template, password:'private'})).toEqual(template);
    expect(parseProfileUpload({address:template.address,broker:template.broker,profile:{...template, account:{server:template.server,login:123,password:'private'}}})).toEqual(template);
  });
  it('rejects malformed template fields before upload', () => {
    for (const patch of [{server:''},{server:'bad\nserver'},{address:'host:0'},{address:'bad host:443'},{client_build:6181},{server_build:0},{server_build:1.5},{environment:''},{environment:'é'.repeat(8193)}]) expect(() => parseProfileUpload({...template,...patch})).toThrow();
    expect(() => parseProfileUpload({profile:null})).toThrow();
  });
  it('bounds the file before reading and sanitizes JSON and UTF-8 errors', async () => {
    let read = false;
    await expect(readProfileUpload({size:65537,arrayBuffer:async () => {read=true; return new ArrayBuffer(0);}})).rejects.toThrow('64 KiB');
    expect(read).toBe(false);
    const invalid = new TextEncoder().encode('{"password":"private-secret", broken}');
    await expect(readProfileUpload({size:invalid.byteLength,arrayBuffer:async () => invalid.buffer})).rejects.toThrow('valid UTF-8 JSON');
    await expect(readProfileUpload({size:1,arrayBuffer:async () => new Uint8Array([255]).buffer})).rejects.toThrow('valid UTF-8 JSON');
  });
});
