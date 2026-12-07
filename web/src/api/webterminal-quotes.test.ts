// @vitest-environment node
/// <reference types="node" />
import {readFile} from 'node:fs/promises';
import {deflateSync} from 'node:zlib';
import {beforeAll,expect,it} from 'vitest';
import {loadWebTerminalCodec} from '../wasm/engines';
import {WebTerminalQuoteDecoder,webTerminalQuoteDecoder} from './webterminal-quotes';
beforeAll(async()=>{await loadWebTerminalCodec(Uint8Array.from(await readFile(new URL('../wasm/generated/mt5_webterm/mt5_webterm_bg.wasm',import.meta.url))));});
function catalog():Uint8Array<ArrayBuffer>{const raw=new Uint8Array(530);const view=new DataView(raw.buffer);view.setUint32(0,1,true);view.setUint16(4,88,true);view.setUint32(196,3,true);view.setUint32(200,94,true);return Uint8Array.from([0,0,0,0,...deflateSync(raw)]);}
function packet(command:8|17,bid:number,ask:number):Uint8Array<ArrayBuffer>{const raw=new Uint8Array(command===8?50:274);const view=new DataView(raw.buffer);view.setUint32(0,94,true);view.setFloat64(command===8?12:20,bid,true);view.setFloat64(command===8?20:44,ask,true);if(command===17)view.setBigInt64(208,9223372036854775807n,true);return raw;}
it('decodes actual opaque WASM quote sources without inventing freshness or a local clock',async()=>{
  const decoder=await WebTerminalQuoteDecoder.create(catalog());
  const push=decoder.decode(packet(8,123000,124000),8);expect(push).toMatchObject({source:'quote-push',freshness:'not-established',quotes:[{symbol:'X',symbol_id:94,price:{state:'quoted',bid:123,ask:124},server_time_ms:null}]});
  const stats=decoder.decode(packet(17,123000,124000),17);expect(stats.quotes[0]?.server_time_ms).toBe('9223372036854775807');
  expect(()=>webTerminalQuoteDecoder({...push,quotes:push.quotes.map(row=>({...row,server_time_ms:'0'}))},'')).toThrow();decoder.close();decoder.close();expect(()=>decoder.decode(packet(8,1,2),8)).toThrow(/closed/);
});
it('retains unquoted/crossed states and refuses malformed values or unknown catalog identities',async()=>{
  const decoder=await WebTerminalQuoteDecoder.create(catalog());expect(decoder.decode(packet(8,0,124000),8).quotes[0]?.price.state).toBe('unquoted');expect(decoder.decode(packet(8,124000,123000),8).quotes[0]?.price.state).toBe('crossed');
  for(const amount of [NaN,Infinity,-1])expect(()=>decoder.decode(packet(8,amount,1),8)).toThrow();
  expect(()=>decoder.decode(new Uint8Array(49),8)).toThrow();expect(()=>decoder.decode(new Uint8Array(50),8)).toThrow();decoder.close();
});
