/// <reference types="node" />
import { createServer } from 'node:http';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import type { Duplex } from 'node:stream';

/** Loopback RFC6455 test peer; never used as an application broker provider. */
export async function websocketPeer(reply: (packet: Uint8Array) => Uint8Array | null) {
  const server = createServer();
  const sockets = new Set<Duplex>();
  server.on('upgrade', (request, socket, head) => {
    sockets.add(socket); socket.on('error', () => undefined);
    const key = request.headers['sec-websocket-key'];
    const accept = createHash('sha1').update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest('base64');
    socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
    let buffered = Buffer.alloc(0);
    const consume = (chunk: Buffer) => {
      buffered = Buffer.concat([buffered, chunk]);
      while (buffered.length >= 2) {
        let length = (buffered[1] ?? 0) & 127;
        let maskOffset = 2;
        if (length === 126) {
          if (buffered.length < 4) return;
          length = buffered.readUInt16BE(2); maskOffset = 4;
        } else if (length === 127) {
          if (buffered.length < 10) return;
          const size = buffered.readBigUInt64BE(2);
          if (size > 16n * 1024n * 1024n) { socket.destroy(); return; }
          length = Number(size); maskOffset = 10;
        }
        if (((buffered[1] ?? 0) & 128) === 0) { socket.destroy(); return; }
        const start = maskOffset + 4;
        if (buffered.length < length + start) return;
        const opcode = (buffered[0] ?? 0) & 15;
        const mask = buffered.subarray(maskOffset, start);
        const payload = buffered.subarray(start, length + start).map((value, index) => value ^ (mask[index % 4] ?? 0));
        buffered = buffered.subarray(length + start);
        if (opcode === 8) { socket.end(Buffer.from([0x88, 0])); return; }
        if (opcode !== 2) continue;
        const response = reply(payload);
        if (response !== null) {
          if (response.length > 65535) throw new Error('Fixture response exceeds supported size');
          const header = response.length < 126 ? Buffer.from([0x82, response.length]) : Buffer.from([0x82, 126, response.length >> 8, response.length & 255]);
          socket.write(Buffer.concat([header, Buffer.from(response)]));
        }
      }
    };
    socket.on('data', consume);
    if (head.length) consume(head);
  });
  server.listen(0, '127.0.0.1'); await once(server, 'listening');
  const address = server.address();
  if (!address || typeof address === 'string') throw new Error('Missing fixture address');
  return {
    socketFactory: () => new WebSocket(`ws://127.0.0.1:${address.port}/terminal`),
    close: async () => { for (const socket of sockets) socket.destroy(); await new Promise<void>(resolve => server.close(() => resolve())); },
  };
}
