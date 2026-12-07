import {object,str} from '../api/decode';
import {runChartScriptInWorker} from './scripts-runtime';

let accepted=false;
self.onmessage=async event=>{
  if(accepted)return;
  accepted=true;
  try{
    const request=object({input_json:str})(event.data,'script');
    const output_json=await runChartScriptInWorker(request.input_json);
    self.postMessage({kind:'completed',output_json});
  }catch{self.postMessage({kind:'failed'});}
};

