import {array,bool,decodeJson,DecodeError,num,object,oneOf,str,unknownValue,type Decoder,type Infer} from '../api/decode';
import {Problem} from '../api/http';
import {loadExecutionPolicy} from './policy';

export const SCRIPT_REQUEST_BYTES=4*1024*1024;
const OUTPUT_BYTES=16*1024*1024;
const text=(max:number):Decoder<string>=>(value,path)=>{const parsed=str(value,path);if(new TextEncoder().encode(parsed).length>max)throw new DecodeError(path,'bounded script text');return parsed;};
const integer:Decoder<number>=(value,path)=>{const parsed=num(value,path);if(!Number.isSafeInteger(parsed)||parsed<0)throw new DecodeError(path,'exact nonnegative script counter');return parsed;};
const nullable=<T>(decoder:Decoder<T>):Decoder<T|null>=>(value,path)=>value===null?null:decoder(value,path);
const colour:Decoder<string>=(value,path)=>{const parsed=str(value,path);if(!/^#[0-9a-f]{6}$/i.test(parsed))throw new DecodeError(path,'script colour');return parsed;};
const point:Decoder<[number,number]>=(value,path)=>{const parsed=array(num)(value,path);const time=parsed[0],price=parsed[1];if(parsed.length!==2||time===undefined||price===undefined||!Number.isInteger(time))throw new DecodeError(path,'script point');return [time,price];};
const plot=object({title:text(240),colour:nullable(colour),width:num,points:array(point)});
const drawing=object({shape:oneOf(['hline','hray','trend_line','ray','rect','text']),points:array(point),text:text(800),colour:nullable(colour),width:num,alert:bool,timeframe:text(128)});
const input=object({name:text(240),kind:oneOf(['int','float','bool','colour']),default:unknownValue,value:unknownValue,min:(value,path)=>value===undefined?null:nullable(num)(value,path),max:(value,path)=>value===undefined?null:nullable(num)(value,path)});
const outputShape=object({plots:array(plot),drawings:array(drawing),inputs:array(input),log:array(text(800)),error:nullable(object({line:nullable(integer),column:nullable(integer),message:text(16384)})),operations:integer});
export type ChartScriptOutput=Infer<typeof outputShape>;
const output:Decoder<ChartScriptOutput>=(value,path)=>{
  const result=outputShape(value,path);
  if(result.plots.length>20||result.drawings.length>200||result.inputs.length>32||result.log.length>100||result.operations>5000001||result.plots.some(item=>item.points.length>10000||item.width<=0||item.width>20)||result.drawings.some(item=>item.points.length!==(item.shape==='hline'||item.shape==='hray'||item.shape==='text'?1:2)||item.width<=0||item.width>20)||result.error&&(result.plots.length||result.drawings.length))throw new DecodeError(path,'bounded script output');
  for(const item of result.inputs)for(const value of [item.default,item.value]){
    const valid=item.kind==='bool'?typeof value==='boolean':item.kind==='colour'?typeof value==='string'&&/^#[0-9a-f]{6}$/i.test(value):typeof value==='number'&&Number.isFinite(value)&&(item.kind!=='int'||Number.isInteger(value));
    if(!valid)throw new DecodeError(path,'typed script input');
  }
  return result;
};
export function boundedScriptRequest(inputJson:string){if(new TextEncoder().encode(inputJson).length>SCRIPT_REQUEST_BYTES)throw new Problem('The chart script request is too large.');}

/** Worker entry and actual-WASM checks keep the native JSON, including Int64 literals. */
export async function runChartScriptInWorker(inputJson:string):Promise<string>{
  boundedScriptRequest(inputJson);const module=await loadExecutionPolicy();
  if(!('evaluate_chart_script'in module)||typeof module.evaluate_chart_script!=='function')throw new Problem('The chart script WASM module is unavailable.');
  const raw:unknown=module.evaluate_chart_script(inputJson);
  if(typeof raw!=='string'||new TextEncoder().encode(raw).length>OUTPUT_BYTES)throw new Problem('The chart script returned invalid data.');
  return validateChartScriptOutput(raw);
}

/** A renderer must refuse coordinates that JavaScript cannot represent exactly. */
export function chartScriptForDisplay(raw:string):ChartScriptOutput{
  if(new TextEncoder().encode(raw).length>OUTPUT_BYTES)throw new Problem('The chart script output is too large.');
  const parsed=decodeJson(output,raw);
  if([...parsed.plots,...parsed.drawings].some(item=>item.points.some(([time])=>!Number.isSafeInteger(time)))||parsed.inputs.some(item=>item.kind==='int'&&[item.default,item.value].some(value=>typeof value!=='number'||!Number.isSafeInteger(value))))throw new Problem('The chart script contains times outside exact browser chart coordinates.');
  return parsed;
}


export function validateChartScriptOutput(raw:string):string{if(new TextEncoder().encode(raw).length>OUTPUT_BYTES)throw new Problem('The chart script returned invalid data.');decodeJson(output,raw);return raw;}

