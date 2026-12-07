// @vitest-environment node
import {afterEach,expect,it,vi} from 'vitest';
import {resolveHubPath} from './hub-origin';
import {Problem,request} from './http';
import {str} from './decode';

afterEach(()=>{vi.unstubAllGlobals();vi.unstubAllEnvs();});

it('keeps ordinary website requests on their existing origin',()=>{
  expect(resolveHubPath('/v1/me',{protocol:'https:',configuredOrigin:'https://other.example'})).toBe('/v1/me');
});
it('routes installed-app collaboration only to the exact configured secure origin',()=>{
  expect(resolveHubPath('/v1/site',{protocol:'isolated-app:',configuredOrigin:'https://hub.example'})).toBe('https://hub.example/v1/site');
  expect(resolveHubPath('/v1/journal/entries',{protocol:'isolated-app:',configuredOrigin:'https://hub.example:444'})).toBe('https://hub.example:444/v1/journal/entries');
  for(const configuredOrigin of [undefined,'http://hub.example','https://*.example','https://hub.example:0','https://user:secret@hub.example','https://hub.example/','https://hub.example/path','https://hub.example?secret=x','https://hub.example#fragment']) {
    expect(()=>resolveHubPath('/v1/me',{protocol:'isolated-app:',configuredOrigin})).toThrow(Problem);
  }
});
it('refuses installed-app Hub trading and alternate destination paths',()=>{
  for(const path of ['/v1/trading','/v1/trading?state=1','/v1/trading/core/state','/v1/x/../trading/core/state','/v1/%74rading/core/state','/v1/trading%2fcore/state','/v1/%2e%2e/other','https://other.example/v1/me','//other.example/v1/me','/v1/me#secret','/v1/\nme','/v1/\\me']) {
    expect(()=>resolveHubPath(path,{protocol:'isolated-app:',configuredOrigin:'https://hub.example'})).toThrow(Problem);
  }
});

it('refuses installed-app trading before network dispatch and never falls back',async()=>{
  vi.stubGlobal('location',{protocol:'isolated-app:'});
  vi.stubEnv('VITE_HUB_ORIGIN','https://hub.example');
  const fetcher=vi.fn();vi.stubGlobal('fetch',fetcher);
  await expect(request('/v1/trading/core/state',str,{token:'synthetic-member-token'})).rejects.toThrow(Problem);
  expect(fetcher).not.toHaveBeenCalled();
  vi.stubEnv('VITE_HUB_ORIGIN','https://*.example');
  await expect(request('/v1/me',str,{token:'synthetic-member-token'})).rejects.toThrow(Problem);
  expect(fetcher).not.toHaveBeenCalled();
});

it('dispatches installed-app collaboration to its configured Hub exactly once',async()=>{
  vi.stubGlobal('location',{protocol:'isolated-app:'});vi.stubEnv('VITE_HUB_ORIGIN','https://hub.example');
  const fetcher=vi.fn().mockResolvedValue(new Response(JSON.stringify('member'),{status:200}));vi.stubGlobal('fetch',fetcher);
  expect(await request('/v1/me',str,{token:'synthetic-member-token'})).toBe('member');
  expect(fetcher).toHaveBeenCalledTimes(1);
  expect(fetcher).toHaveBeenCalledWith('https://hub.example/v1/me',expect.objectContaining({headers:expect.objectContaining({Authorization:'Bearer synthetic-member-token'})}));
});
