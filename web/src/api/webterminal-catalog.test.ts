// @vitest-environment node
/// <reference types="node" />
import {readFile} from 'node:fs/promises';
import {deflateSync,deflateRawSync} from 'node:zlib';
import {beforeAll,expect,it} from 'vitest';
import {loadWebTerminalCodec} from '../wasm/engines';
import {decodeWebTerminalCatalog,webTerminalCatalogDecoder} from './webterminal-catalog';
beforeAll(async()=>{
  const bytes=await readFile(new URL('../wasm/generated/mt5_webterm/mt5_webterm_bg.wasm',import.meta.url));
  await loadWebTerminalCodec(Uint8Array.from(bytes));
});
function raw():Uint8Array<ArrayBuffer> {
  const raw=new Uint8Array(4+526);const view=new DataView(raw.buffer);view.setUint32(0,1,true);
  for(const [index,char]of [...'XAUUSD'].entries())view.setUint16(4+index*2,char.charCodeAt(0),true);
  view.setUint32(4+192,3,true);view.setUint32(4+196,4294967295,true);view.setUint32(4+456,2,true);return raw;
}
function compressed(raw:Uint8Array,zlib=true):Uint8Array<ArrayBuffer> {
  return Uint8Array.from([91,87,65,83,...(zlib?deflateSync(raw):deflateRawSync(raw))]);
}
it('decodes both actual WASM compression forms without promoting precision to a trading specification',async()=>{
  for(const zlib of [true,false]) {
    const catalog=await decodeWebTerminalCatalog(compressed(raw(),zlib));
    expect(catalog).toEqual({schema_version:1,symbols:[{name:'XAUUSD',id:4294967295,digits:3,calc_mode:2,point:0.001,full_spec:false}]});
    expect(()=>webTerminalCatalogDecoder({...catalog,symbols:catalog.symbols.map(row=>({...row,full_spec:true}))},'')).toThrow();
  }
});
it('refuses trailing/truncated/overexpanded compressed streams and invalid or duplicate identities',async()=>{
  const body=compressed(raw());
  for(const invalid of [body.subarray(0,body.length-1),Uint8Array.from([...body,0]),compressed(new Uint8Array(2630005))])await expect(decodeWebTerminalCatalog(invalid)).rejects.toBeDefined();
  const invalid=raw();new DataView(invalid.buffer).setUint32(4+192,13,true);await expect(decodeWebTerminalCatalog(compressed(invalid))).rejects.toBeDefined();
  const catalog=await decodeWebTerminalCatalog(body);expect(()=>webTerminalCatalogDecoder({...catalog,symbols:[...catalog.symbols,...catalog.symbols]},'')).toThrow();
});
