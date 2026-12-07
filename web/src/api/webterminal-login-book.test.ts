// @vitest-environment node
/// <reference types="node" />
import {readFile} from 'node:fs/promises';
import {beforeAll,expect,it} from 'vitest';
import {loadWebTerminalCodec} from '../wasm/engines';
import {decodeWebTerminalLoginBook,webTerminalLoginBookDecoder} from './webterminal-login-book';
beforeAll(async()=>{
  const bytes=await readFile(new URL('../wasm/generated/mt5_webterm/mt5_webterm_bg.wasm',import.meta.url));
  await loadWebTerminalCodec(Uint8Array.from(bytes));
});
function text(body:Uint8Array,offset:number,value:string):void {
  const view=new DataView(body.buffer,body.byteOffset,body.byteLength);
  for(let index=0;index<value.length;index++)view.setUint16(offset+index*2,value.charCodeAt(index),true);
}
function fixture():Uint8Array<ArrayBuffer> {
  const body=new Uint8Array(8+344+356);const view=new DataView(body.buffer);
  view.setUint32(0,1,true);const pos=4;
  view.setBigUint64(pos,18446744073709551615n,true);view.setUint32(pos+16,4294967295,true);text(body,pos+24,'XAUUSD');
  view.setFloat64(pos+92,2000,true);view.setBigUint64(pos+124,18446744073709551615n,true);view.setBigUint64(pos+172,18446744073709551615n,true);
  view.setFloat64(pos+132,-12.5,true);view.setFloat64(pos+156,-1.25,true);text(body,pos+188,'Position comment');
  view.setUint32(4+344,1,true);const order=8+344;
  view.setBigUint64(order,18446744073709551615n,true);text(body,order+72,'XAUUSD');view.setUint32(order+136,4294967295,true);
  view.setUint32(order+140,4294967295,true);view.setUint32(order+148,2,true);view.setUint32(order+156,3,true);
  view.setFloat64(order+164,1990,true);view.setBigUint64(order+212,18446744073709551615n,true);view.setBigUint64(order+224,18446744073709551615n,true);
  return body;
}
it('preserves exact IDs and volumes, raw server clocks and historical semantics through actual WASM',async()=>{
  const result=await decodeWebTerminalLoginBook(fixture());
  expect(result).toMatchObject({source:'login-snapshot',freshness:'not-established'});
  expect(result.positions[0]).toMatchObject({ticket:'18446744073709551615',magic:'18446744073709551615',volume_units:'18446744073709551615',profit:-12.5,commission:-1.25,server_time:4294967295});
  expect(result.orders[0]).toMatchObject({ticket:'18446744073709551615',volume_units:'18446744073709551615',server_expiry:4294967295});
  expect(()=>webTerminalLoginBookDecoder({...result,source:'live-book'},'')).toThrow();
  expect(()=>webTerminalLoginBookDecoder({...result,freshness:'fresh'},'')).toThrow();
});
it('refuses partial, trailing, nonfinite and duplicate records instead of inventing an empty book',async()=>{
  const body=fixture();
  for(const invalid of [body.subarray(0,7),body.subarray(0,body.length-1),Uint8Array.from([...body,0])])await expect(decodeWebTerminalLoginBook(invalid)).rejects.toBeDefined();
  const invalid=body.slice();new DataView(invalid.buffer).setFloat64(4+92,NaN,true);await expect(decodeWebTerminalLoginBook(invalid)).rejects.toBeDefined();
  const valid=await decodeWebTerminalLoginBook(body);
  expect(()=>webTerminalLoginBookDecoder({...valid,positions:[...valid.positions,...valid.positions]},'')).toThrow();
  expect(await decodeWebTerminalLoginBook(new Uint8Array(8))).toEqual({schema_version:1,source:'login-snapshot',freshness:'not-established',positions:[],orders:[]});
});
