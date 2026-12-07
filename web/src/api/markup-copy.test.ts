import {afterEach,expect,it,vi} from 'vitest';
import {Markup} from './markup';
import {Hub} from './hub';
import {Session} from './session';
import type {Tokens} from './types';
const tokens:Tokens={access_token:'synthetic-access',access_expires_in:900,refresh_token:'synthetic-refresh',refresh_expires_in:1000,
  user:{id:1,tenant_id:'tmt',email:'viewer@example.invalid',name:'Viewer',role:'customer',provider:false, must_change_password: false}};
afterEach(()=>{vi.restoreAllMocks();vi.unstubAllGlobals();});
function setup(answer:()=>Promise<Response>) {
  const refresh=vi.fn(async()=>tokens);
  const session=new Session({brand:'tmt',store:{get:()=>null,set:()=>{},clear:()=>{}},lock:(_name,run)=>run(),refresh,logout:async()=>{}});
  session.accept(tokens);const fetcher=vi.fn(answer);vi.stubGlobal('fetch',fetcher);
  return {session,refresh,fetcher,api:new Markup(new Hub('tmt',session))};
}
it('requires a reviewed positive copy revision before dispatch',async()=>{
  const {api,fetcher}=setup(async()=>new Response('{}'));
  for (const version of [0,-1,NaN,Number.MAX_SAFE_INTEGER+1]) await expect(api.copyChart(7,true,version)).rejects.toThrow('chart review');
  expect(fetcher).not.toHaveBeenCalled();
});
it('sends the exact reviewed revision once and never refreshes or replays a rejected copy',async()=>{
  const {api,fetcher,refresh}=setup(async()=>new Response('{"error":"unauthorized"}',{status:401}));
  await expect(api.copyChart(7,true,3)).rejects.toMatchObject({status:401});
  expect(fetcher).toHaveBeenCalledTimes(1);
  expect(fetcher.mock.calls[0]).toMatchObject({0:'/v1/charts/7/copy?expected_version=3',1:{method:'PUT'}});
  expect(refresh).not.toHaveBeenCalled();
});
it('rejects delayed acknowledgments and further writes after the reviewed member is replaced',async()=>{
  let finish:(response:Response)=>void=()=>{};
  const {api,session,fetcher}=setup(()=>new Promise(resolve=>{finish=resolve;}));
  const pending=api.copyChart(7,true,3);const held=expect(pending).rejects.toThrow('sign-in changed');
  await vi.waitFor(()=>expect(fetcher).toHaveBeenCalledTimes(1));
  session.accept({...tokens,user:{...tokens.user,id:2}});finish(new Response('{}'));await held;
  await expect(api.copyChart(7,false,3)).rejects.toThrow('session changed');expect(fetcher).toHaveBeenCalledTimes(1);
});
