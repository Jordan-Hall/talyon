import {object,oneOf,str} from '../api/decode';
import {Problem} from '../api/http';
import {boundedScriptRequest,validateChartScriptOutput} from './scripts-runtime';
import workerAsset from './scripts.worker.ts?worker&url';
export {SCRIPT_REQUEST_BYTES,runChartScriptInWorker,chartScriptForDisplay,type ChartScriptOutput} from './scripts-runtime';
let running=0;
const workerUrl=new URL(workerAsset,import.meta.url).href;
const policies=new WeakMap<object,object>();
function startWorker():Worker{
  const factory:unknown=Reflect.get(globalThis,'trustedTypes');
  if(factory===undefined)return new Worker(workerUrl,{type:'module'});
  if(typeof factory!=='object'||factory===null)throw new Problem('Trusted worker URLs are unavailable.');
  let policy=policies.get(factory);
  if(!policy){
    const createPolicy:unknown=Reflect.get(factory,'createPolicy');
    if(typeof createPolicy!=='function')throw new Problem('Trusted worker URLs are unavailable.');
    const created:unknown=Reflect.apply(createPolicy,factory,['gold-desk-chart-script-worker',{
      createScriptURL(value:unknown){if(value!==workerUrl)throw new Problem('The chart script refused an untrusted worker URL.');return workerUrl;},
    }]);
    if(typeof created!=='object'||created===null)throw new Problem('Trusted worker URLs are unavailable.');
    policy=created;policies.set(factory,policy);
  }
  const createScriptURL:unknown=Reflect.get(policy,'createScriptURL');
  if(typeof createScriptURL!=='function')throw new Problem('Trusted worker URLs are unavailable.');
  const trusted:unknown=Reflect.apply(createScriptURL,policy,[workerUrl]);
  // Preserve the browser's TrustedScriptURL object at the sink; converting it
  // to text would discard the Trusted Types protection.
  const constructed:unknown=Reflect.construct(Worker,[trusted,{type:'module'}]);
  if(!(constructed instanceof Worker))throw new Problem('The chart script worker could not start.');
  return constructed;
}
export function evaluateChartScript(inputJson:string,options:{signal?:AbortSignal}={}):Promise<string>{
  boundedScriptRequest(inputJson);
  if(options.signal?.aborted)return Promise.reject(new Problem('Chart script cancelled.'));
  if(running>=2)return Promise.reject(new Problem('Two chart scripts are already running.'));
  return new Promise((resolve,reject)=>{
    let worker:Worker;
    try{worker=startWorker();}catch{reject(new Problem('The chart script worker could not start.'));return;}
    running++;let settled=false;
    const finish=(raw:string|null,error:Problem|null)=>{if(settled)return;settled=true;clearTimeout(timer);options.signal?.removeEventListener('abort',abort);worker.onmessage=null;worker.onerror=null;worker.onmessageerror=null;worker.terminate();running--;if(error)reject(error);else if(raw!==null)resolve(raw);};
    const abort=()=>finish(null,new Problem('Chart script cancelled.'));
    const timer=setTimeout(()=>finish(null,new Problem('The chart script exceeded its worker time limit.')),5000);
    worker.onerror=()=>finish(null,new Problem('The chart script worker stopped unexpectedly.'));
    worker.onmessageerror=()=>finish(null,new Problem('The chart script worker returned invalid data.'));
    worker.onmessage=event=>{try{const message=object({kind:oneOf(['completed','failed'])})(event.data,'worker');if(message.kind==='failed'){finish(null,new Problem('The chart script worker stopped unexpectedly.'));return;}const reply=object({output_json:str})(event.data,'worker');validateChartScriptOutput(reply.output_json);finish(reply.output_json,null);}catch{finish(null,new Problem('The chart script worker returned invalid data.'));}};
    options.signal?.addEventListener('abort',abort,{once:true});
    if(options.signal?.aborted){abort();return;}
    try{worker.postMessage({input_json:inputJson});}catch{finish(null,new Problem('The chart script worker could not receive its input.'));}
  });
}



