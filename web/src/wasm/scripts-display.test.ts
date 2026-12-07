import {expect,it} from 'vitest';
import {chartScriptForDisplay} from './scripts';
const empty={plots:[],drawings:[],inputs:[],log:[],error:null,operations:0};
it('refuses malformed drawing context, partial error output and unsafe integer input settings',()=>{
  for(const value of [{...empty,drawings:[{shape:'hline',points:[[1700000000,10],[1700000900,11]],text:'',colour:null,width:2,alert:false,timeframe:'M15'}]},
    {...empty,error:{line:1,column:1,message:'Stopped'},plots:[{title:'Close',colour:null,width:2,points:[[1700000000,10]]}]},
    {...empty,inputs:[{name:'Count',kind:'int',default:9007199254740992,value:9007199254740992}]}])expect(()=>chartScriptForDisplay(JSON.stringify(value))).toThrow();
});
it('retains the native declared input limits for the settings form',()=>{
  expect(chartScriptForDisplay(JSON.stringify({...empty,inputs:[{name:'Period',kind:'int',default:14,value:20,min:1,max:50}]})).inputs[0]).toMatchObject({min:1,max:50,value:20});
});
