import {array,DecodeError,decodeJson,num,object,oneOf,str,type Decoder,type Infer} from './decode';
import {Problem} from './http';
import {loadWebTerminalCodec} from '../wasm/engines';
const integer=(min:number,max:number):Decoder<number>=>(value,path)=>{const result=num(value,path);if(!Number.isInteger(result)||result<min||result>max)throw new DecodeError(path,'bounded quote integer');return result;};
const clock:Decoder<string|null>=(value,path)=>{
  if(value===null)return null;
  if(typeof value!=='string'||value.length>20||!/^(0|[1-9]\d*|-[1-9]\d*)$/.test(value)||BigInt(value)<-9223372036854775808n||BigInt(value)>9223372036854775807n)throw new DecodeError(path,'exact nullable signed broker clock');return value;
};
const priceShape=object({state:oneOf(['quoted','unquoted','crossed']),bid:num,ask:num});
const price:Decoder<Infer<typeof priceShape>>=(value,path)=>{
  const result=priceShape(value,path);
  if(result.bid<0||result.ask<0||result.state==='quoted'&&(result.bid===0||result.ask<result.bid)||result.state==='unquoted'&&(result.bid!==0&&result.ask!==0)||result.state==='crossed'&&(result.bid===0||result.ask===0||result.ask>=result.bid))throw new DecodeError(path,'quote state matching nonnegative prices');return result;
};
const quote=object({symbol:str,symbol_id:integer(0,4294967295),price,server_time_ms:clock});
const packetShape=object({schema_version:integer(1,1),source:oneOf(['quote-push','tick-statistics']),freshness:oneOf(['not-established']),quotes:array(quote)});
export type WebTerminalQuotePacket=Infer<typeof packetShape>;
export const webTerminalQuoteDecoder:Decoder<WebTerminalQuotePacket>=(value,path)=>{
  const result=packetShape(value,path);if(result.quotes.length>5000)throw new DecodeError(path,'bounded quote packet');
  for(const row of result.quotes){if(!row.symbol||row.symbol.length>32||(result.source==='quote-push')!==(row.server_time_ms===null))throw new DecodeError(path,'symbol and broker clock matching packet source');}
  return result;
};
/** Owns one opaque Rust catalog projection. No browser receipt or trade authority. */
export class WebTerminalQuoteDecoder {
  private freed=false;
  private constructor(private readonly codec:Pick<InstanceType<Awaited<ReturnType<typeof loadWebTerminalCodec>>['WebTermReadDecoder']>,'quotes_json'|'free'>){}
  static async create(catalog:Uint8Array):Promise<WebTerminalQuoteDecoder>{
    if(catalog.byteLength<5||catalog.byteLength>2630004)throw new DecodeError('','bounded compressed quote catalog');
    const bytes=catalog.slice();const module=await loadWebTerminalCodec();return new WebTerminalQuoteDecoder(new module.WebTermReadDecoder(bytes));
  }
  decode(body:Uint8Array,command:8|17):WebTerminalQuotePacket {
    if(this.freed)throw new Problem('The local WebTerminal quote decoder is closed.');
    if(body.byteLength>5000*(command===8?50:274))throw new DecodeError('','bounded quote packet');
    const result=decodeJson(webTerminalQuoteDecoder,this.codec.quotes_json(body.slice(),command));
    if(result.source!==(command===8?'quote-push':'tick-statistics'))throw new DecodeError('','matching quote packet command');return result;
  }
  close():void {if(this.freed)return;this.freed=true;this.codec.free();}
}
