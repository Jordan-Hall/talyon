import assert from "node:assert/strict";
import net from "node:net";
import test from "node:test";
import { createLocalRelayServer } from "../public/local-relay.mjs";

test("local loopback relay pipes opaque binary frames to TCP and back", async () => {
  const echo = net.createServer((sock) => {
    sock.on("data", (chunk) => sock.write(Buffer.concat([Buffer.from([0xaa]), chunk])));
  });
  const tcpPort = await new Promise((resolve) => {
    echo.listen(0, "127.0.0.1", () => resolve(echo.address().port));
  });
  const relay = createLocalRelayServer({ port: 0, allowPrivate: true });
  const wsPort = await relay.listen();
  try {
    const ws = new WebSocket(`ws://127.0.0.1:${wsPort}/?host=127.0.0.1&port=${tcpPort}`);
    ws.binaryType = "arraybuffer";
    const received = await new Promise((resolve, reject) => {
      ws.addEventListener("open", () => ws.send(new Uint8Array([1, 2, 3, 4])));
      ws.addEventListener("message", (ev) => resolve(new Uint8Array(ev.data)));
      ws.addEventListener("error", () => reject(new Error("WebSocket failed")));
    });
    assert.deepEqual([...received], [0xaa, 1, 2, 3, 4]);
    ws.close();
  } finally {
    await relay.close();
    await new Promise((resolve) => echo.close(resolve));
  }
});

test("local loopback relay refuses private targets by default (SSRF protection)", async () => {
  const relay = createLocalRelayServer({ port: 0, allowPrivate: false });
  const wsPort = await relay.listen();
  try {
    const failed = await new Promise((resolve) => {
      const ws = new WebSocket(`ws://127.0.0.1:${wsPort}/?host=127.0.0.1&port=22`);
      ws.addEventListener("open", () => {
        ws.close();
        resolve(false);
      });
      ws.addEventListener("error", () => resolve(true));
    });
    assert.equal(failed, true);
  } finally {
    await relay.close();
  }
});
