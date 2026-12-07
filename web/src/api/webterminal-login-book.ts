import {array,DecodeError,decodeJson,num,object,oneOf,str,type Decoder,type Infer} from './decode';
import {loadWebTerminalCodec} from '../wasm/engines';

const u64:Decoder<string>=(value,path)=>{
  if(typeof value!=='string' || !/^(0|[1-9]\d{0,19})$/.test(value) || BigInt(value)>18446744073709551615n)throw new DecodeError(path,'exact unsigned 64-bit decimal string');
  return value;
};
const ticket:Decoder<string>=(value,path)=>{
  const result=u64(value,path);if(result==='0')throw new DecodeError(path,'positive broker ticket');return result;
};
const integer=(min:number,max:number):Decoder<number>=>(value,path)=>{
  const result=num(value,path);if(!Number.isInteger(result) || result<min || result>max)throw new DecodeError(path,'bounded integer');return result;
};
const text:Decoder<string>=(value,path)=>{
  const result=str(value,path);if(result.length>32 || /[\u0000-\u001f\u007f]/.test(result))throw new DecodeError(path,'bounded broker text');return result;
};
const symbol:Decoder<string>=(value,path)=>{
  const result=text(value,path);if(!result)throw new DecodeError(path,'broker symbol');return result;
};
export const webTerminalPositionDecoder=object({ticket,magic:u64,symbol,side:integer(0,1),volume_units:u64,price:num,sl:num,tp:num,
  profit:num,commission:num,swap:num,server_time:integer(0,4294967295),comment:text});
export const webTerminalOrderDecoder=(pendingOnly:boolean)=>object({ticket,magic:u64,symbol,kind:integer(pendingOnly?2:0,pendingOnly?7:8),volume_units:u64,price:num,stop_limit:num,sl:num,tp:num,
  server_time:integer(0,4294967295),expiration_type:integer(0,3),server_expiry:integer(0,4294967295),comment:text});
export function webTerminalBookRecords<T extends {ticket:string}>(decoder:Decoder<T>):Decoder<T[]> {
  return(value,path)=>{
    if(!Array.isArray(value) || value.length>5000)throw new DecodeError(path,'at most 5000 login snapshot records');
    const result=array(decoder)(value,path);
    if(new Set(result.map(row=>row.ticket)).size!==result.length)throw new DecodeError(path,'unique broker tickets in this section');
    return result;
  };
}
export const webTerminalLoginBookDecoder=object({schema_version:integer(1,1),source:oneOf(['login-snapshot']),freshness:oneOf(['not-established']),
  positions:webTerminalBookRecords(webTerminalPositionDecoder),orders:webTerminalBookRecords(webTerminalOrderDecoder(true))});
export type WebTerminalLoginBook=Infer<typeof webTerminalLoginBookDecoder>;

/** Command 4 describes the login-time book, even when requested later. */
export async function decodeWebTerminalLoginBook(body:Uint8Array):Promise<WebTerminalLoginBook> {
  if(body.byteLength<8 || body.byteLength>4194304)throw new DecodeError('','bounded login snapshot packet');
  const bytes=body.slice();
  const module=await loadWebTerminalCodec();
  return decodeJson(webTerminalLoginBookDecoder,module.webterm_login_book_json(bytes));
}
