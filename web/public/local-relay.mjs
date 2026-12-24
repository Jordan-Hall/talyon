#!/usr/bin/env node
/**
 * Talyon Local Relay — zero-dependency loopback WebSocket-to-TCP bridge.
 *
 * Run on your own machine so your browser's encrypted MT5 WebAssembly session
 * connects straight to your broker from your own IP, with zero broker traffic
 * touching Talyon's servers:
 *
 *   node local-relay.mjs
 *
 * Then in Accounts -> MT5 login -> "Use my own local relay", enter:
 *   ws://127.0.0.1:9443
 *
 * Options:
 *   --port 9443           Loopback port to listen on (default: 9443)
 *   --allow-origin <url>  Allow an additional browser Origin (repeatable)
 *   --allow-private       Allow connecting to loopback/private TCP targets (testing only)
 */

import http from "node:http";
import net from "node:net";
import dns from "node:dns/promises";
import crypto from "node:crypto";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";

const WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const MAX_FRAME_BYTES = 16 * 1024 * 1024 + 9;
const DEFAULT_ORIGINS = new Set([
  "https://talyontrading.com",
  "https://www.talyontrading.com",
  "https://app.talyontrading.com",
  "http://127.0.0.1",
  "http://localhost",
]);

function isPrivateIp(ip) {
  const v = net.isIP(ip);
  if (v === 4) {
    const [a, b] = ip.split(".").map(Number);
    return (
      a === 0 ||
      a === 10 ||
      a === 127 ||
      (a === 100 && b >= 64 && b <= 127) ||
      (a === 169 && b === 254) ||
      (a === 172 && b >= 16 && b <= 31) ||
      (a === 192 && b === 168) ||
      a >= 224
    );
  }
  if (v === 6) {
    const low = ip.toLowerCase();
    return (
      low === "::1" ||
      low === "::" ||
      low.startsWith("fc") ||
      low.startsWith("fd") ||
      low.startsWith("fe80:") ||
      low.startsWith("::ffff:127.") ||
      low.startsWith("::ffff:10.") ||
      low.startsWith("::ffff:192.168.")
    );
  }
  return true;
}

function originAllowed(origin, extraOrigins) {
  if (!origin) return true;
  if (extraOrigins.has(origin) || DEFAULT_ORIGINS.has(origin)) return true;
  try {
    const u = new URL(origin);
    if (u.protocol === "http:" && (u.hostname === "127.0.0.1" || u.hostname === "localhost")) return true;
    if (u.protocol === "https:" && (u.hostname === "talyontrading.com" || u.hostname.endsWith(".talyontrading.com"))) return true;
  } catch {
    return false;
  }
  return false;
}

function encodeWsFrame(opcode, payload) {
  const len = payload.length;
  let header;
  if (len < 126) {
    header = Buffer.from([0x80 | opcode, len]);
  } else if (len < 65536) {
    header = Buffer.alloc(4);
    header[0] = 0x80 | opcode;
    header[1] = 126;
    header.writeUInt16BE(len, 2);
  } else {
    header = Buffer.alloc(10);
    header[0] = 0x80 | opcode;
    header[1] = 127;
    header.writeBigUInt64BE(BigInt(len), 2);
  }
  return Buffer.concat([header, payload]);
}

function createFrameDecoder(onMessage, onPing, onClose, onError) {
  let buf = Buffer.alloc(0);
  let fragOp = 0;
  let fragChunks = [];
  let fragLen = 0;

  return (chunk) => {
    buf = buf.length ? Buffer.concat([buf, chunk]) : chunk;
    while (buf.length >= 2) {
      const b0 = buf[0];
      const b1 = buf[1];
      const fin = (b0 & 0x80) !== 0;
      const opcode = b0 & 0x0f;
      const masked = (b1 & 0x80) !== 0;
      if (!masked) {
        onError(new Error("Client WebSocket frames must be masked."));
        return;
      }
      let offset = 2;
      let len = b1 & 0x7f;
      if (len === 126) {
        if (buf.length < 4) return;
        len = buf.readUInt16BE(2);
        offset = 4;
      } else if (len === 127) {
        if (buf.length < 10) return;
        const big = buf.readBigUInt64BE(2);
        if (big > BigInt(MAX_FRAME_BYTES)) {
          onError(new Error("Oversized WebSocket frame."));
          return;
        }
        len = Number(big);
        offset = 10;
      }
      if (len > MAX_FRAME_BYTES) {
        onError(new Error("Oversized WebSocket frame."));
        return;
      }
      if (buf.length < offset + 4 + len) return;
      const mask = buf.subarray(offset, offset + 4);
      const payload = Buffer.allocUnsafe(len);
      for (let i = 0; i < len; i++) {
        payload[i] = buf[offset + 4 + i] ^ mask[i & 3];
      }
      buf = buf.subarray(offset + 4 + len);

      if (opcode === 0x8) {
        onClose();
        return;
      }
      if (opcode === 0x9) {
        onPing(payload);
        continue;
      }
      if (opcode === 0xa) continue;

      if (opcode === 0x0) {
        if (!fragOp) {
          onError(new Error("Unexpected continuation frame."));
          return;
        }
        fragLen += payload.length;
        if (fragLen > MAX_FRAME_BYTES) {
          onError(new Error("Oversized fragmented message."));
          return;
        }
        fragChunks.push(payload);
        if (fin) {
          const full = Buffer.concat(fragChunks);
          const op = fragOp;
          fragOp = 0;
          fragChunks = [];
          fragLen = 0;
          if (op === 0x2) onMessage(full);
        }
      } else if (opcode === 0x2 || opcode === 0x1) {
        if (fin) {
          if (opcode === 0x2) onMessage(payload);
        } else {
          fragOp = opcode;
          fragChunks = [payload];
          fragLen = payload.length;
        }
      }
    }
  };
}

export function createLocalRelayServer({ port = 9443, allowOrigins = [], allowPrivate = false } = {}) {
  const extraOrigins = new Set(allowOrigins);
  const server = http.createServer((_req, res) => {
    res.writeHead(200, { "content-type": "text/plain; charset=utf-8" });
    res.end("Talyon local loopback relay is running. Connect via WebSocket.\n");
  });

  server.on("upgrade", async (req, socket, head) => {
    const reject = (code, msg) => {
      socket.end(`HTTP/1.1 ${code} ${msg}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n`);
    };
    const key = req.headers["sec-websocket-key"];
    if (!key || !originAllowed(req.headers.origin, extraOrigins)) {
      reject(403, "Forbidden");
      return;
    }
    let host = "";
    let targetPort = 0;
    try {
      const url = new URL(req.url ?? "/", "http://127.0.0.1");
      host = (url.searchParams.get("host") ?? "").trim();
      targetPort = Number(url.searchParams.get("port"));
    } catch {
      reject(400, "Bad Request");
      return;
    }
    if (!host || host.length > 253 || /[\s/@?#]/.test(host) || !Number.isInteger(targetPort) || targetPort < 1 || targetPort > 65535) {
      reject(400, "Bad Request");
      return;
    }
    let targetIp = host;
    if (!net.isIP(host)) {
      try {
        const resolved = await dns.lookup(host, { family: 0 });
        targetIp = resolved.address;
      } catch {
        reject(502, "Bad Gateway");
        return;
      }
    }
    if (!allowPrivate && isPrivateIp(targetIp)) {
      reject(403, "Private Target Forbidden");
      return;
    }

    const tcp = net.createConnection({ host: targetIp, port: targetPort });
    tcp.setNoDelay(true);
    let upgraded = false;
    let closed = false;
    const shutdown = () => {
      if (closed) return;
      closed = true;
      tcp.destroy();
      socket.destroy();
    };

    tcp.once("error", () => {
      if (!upgraded) reject(502, "Bad Gateway");
      shutdown();
    });

    tcp.once("connect", () => {
      upgraded = true;
      const accept = crypto.createHash("sha1").update(key + WS_GUID).digest("base64");
      socket.write(
        `HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`,
      );
      socket.setNoDelay(true);

      const decode = createFrameDecoder(
        (payload) => {
          if (!tcp.destroyed) tcp.write(payload);
        },
        (payload) => {
          if (!socket.destroyed) socket.write(encodeWsFrame(0x0a, payload));
        },
        () => {
          if (!socket.destroyed) socket.write(encodeWsFrame(0x08, Buffer.alloc(0)));
          shutdown();
        },
        () => shutdown(),
      );

      if (head.length) decode(head);
      socket.on("data", decode);
      socket.on("error", shutdown);
      socket.on("close", shutdown);

      tcp.on("data", (chunk) => {
        if (!socket.destroyed) socket.write(encodeWsFrame(0x02, chunk));
      });
      tcp.on("end", () => {
        if (!socket.destroyed) socket.write(encodeWsFrame(0x08, Buffer.alloc(0)));
        shutdown();
      });
      tcp.on("close", shutdown);
    });
  });

  return {
    server,
    listen: () =>
      new Promise((resolve, reject) => {
        server.once("error", reject);
        server.listen(port, "127.0.0.1", () => {
          const addr = server.address();
          resolve(typeof addr === "object" && addr ? addr.port : port);
        });
      }),
    close: () => new Promise((resolve) => server.close(() => resolve())),
  };
}

const isMain = Boolean(process.argv[1]) && import.meta.url === pathToFileURL(process.argv[1]).href;
if (isMain) {
  const { values } = parseArgs({
    options: {
      port: { type: "string", default: "9443" },
      "allow-origin": { type: "string", multiple: true, default: [] },
      "allow-private": { type: "boolean", default: false },
    },
  });
  const port = Number(values.port);
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    console.error("Invalid --port value.");
    process.exit(1);
  }
  const relay = createLocalRelayServer({
    port,
    allowOrigins: values["allow-origin"],
    allowPrivate: values["allow-private"],
  });
  const bound = await relay.listen();
  console.log(`Talyon local relay listening on ws://127.0.0.1:${bound}`);
  console.log("Encrypted MT5 bytes go straight from this PC to your broker. Press Ctrl+C to stop.");
}
