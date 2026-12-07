import {array,bool,DecodeError,decodeJson,num,object,str,type Decoder,type Infer} from './decode';
import {loadWebTerminalCodec} from '../wasm/engines';
const integer=(min:number,max:number):Decoder<number>=>(value,path)=>{
  const result=num(value,path);if(!Number.isInteger(result)||result<min||result>max)throw new DecodeError(path,'bounded catalog integer');return result;
};
const name:Decoder<string>=(value,path)=>{
  const result=str(value,path);if(!result||result.length>32||/[\u0000-\u001f\u007f]/.test(result))throw new DecodeError(path,'bounded symbol name');return result;
};
const precisionOnly:Decoder<false>=(value,path)=>{if(bool(value,path))throw new DecodeError(path,'precision-only symbol catalog');return false;};
const point:Decoder<number>=(value,path)=>{const result=num(value,path);if(result<=0)throw new DecodeError(path,'positive catalog point');return result;};
const symbol=object({name,id:integer(0,4294967295),digits:integer(0,12),calc_mode:integer(0,4294967295),point,full_spec:precisionOnly});
const symbols:Decoder<Infer<typeof symbol>[]>=(value,path)=>{
  if(!Array.isArray(value)||value.length>5000)throw new DecodeError(path,'at most 5000 catalog symbols');
  const result=array(symbol)(value,path);
  if(new Set(result.map(row=>row.id)).size!==result.length||new Set(result.map(row=>row.name)).size!==result.length)throw new DecodeError(path,'unique symbol IDs and names');
  return result;
};
export const webTerminalCatalogDecoder=object({schema_version:integer(1,1),symbols});
export type WebTerminalCatalog=Infer<typeof webTerminalCatalogDecoder>;
export async function decodeWebTerminalCatalog(body:Uint8Array):Promise<WebTerminalCatalog> {
  if(body.byteLength<5||body.byteLength>2630004)throw new DecodeError('','bounded compressed symbol catalog');
  const bytes=body.slice();const module=await loadWebTerminalCodec();
  return decodeJson(webTerminalCatalogDecoder,module.webterm_symbol_catalog_json(bytes));
}
