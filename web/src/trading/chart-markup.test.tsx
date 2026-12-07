import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {computeChartMarkup} from '../wasm/markup';
vi.mock('../wasm/markup',async original=>({...await original<typeof import('../wasm/markup')>(),computeChartMarkup:vi.fn()}));
vi.mock('./cloud-layers',()=>({CloudLayers:()=>null}));
import {BrokerChart} from './chart';
import {Hub} from '../api/hub';
import {Trading,stateDecoder} from '../api/trading';
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();});

it('calculates closed candles locally and keeps unchanged quote updates from restarting analysis',async()=>{
  const hub=new Hub('local-markup-test');vi.spyOn(hub.session,'accessToken').mockResolvedValue('synthetic-token');
  const api=new Trading(hub);const report=vi.fn();
  const duration=900,boundary=Math.floor(Date.now()/1000/duration)*duration;
  const bars=Array.from({length:10},(_,index)=>({time:boundary+(index-9)*duration,open:10,high:11,low:9,close:10,volume:1}));
  const raw={login:1,server:'Synthetic',currency:'USD',balance:100,equity:100,timestamp_ms:Date.now(),positions:[],orders:[],
    specs:{XAUUSD:{digits:2,tick_size:0.01,tick_value:1,volume_min:0.01,volume_step:0.01,volume_max:100,point:0.01}},quotes:{}};
  const fetcher=vi.fn(async(input:RequestInfo|URL)=>{
    const path=new URL(String(input),'http://synthetic.local').pathname;
    const body=path.endsWith('/bars')?bars:path.endsWith('/drawings')?[]:path.endsWith('/settings')?{markup:{}}:
      path.endsWith('/ranker')?{weights:[0.6,-1.2,1,1.5,0,0],bias:-1.5,samples:0}:{};
    return new Response(JSON.stringify(body));
  });vi.stubGlobal('fetch',fetcher);
  let settle:(value:Awaited<ReturnType<typeof computeChartMarkup>>)=>void=()=>{};
  vi.mocked(computeChartMarkup).mockImplementation(()=>new Promise(resolve=>{settle=resolve;}));
  const view=render(<BrokerChart api={api} state={stateDecoder(raw,'state')} report={report}/>);
  await waitFor(()=>expect(computeChartMarkup).toHaveBeenCalledTimes(1));
  expect(vi.mocked(computeChartMarkup).mock.calls[0]?.[0].bars).toEqual(bars.slice(0,-1));
  expect(fetcher.mock.calls.some(([url])=>String(url).includes('/markup?'))).toBe(false);
  view.rerender(<BrokerChart api={api} state={stateDecoder({...raw,timestamp_ms:raw.timestamp_ms+1},'state')} report={report}/>);
  await act(async()=>{});expect(computeChartMarkup).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByLabelText('Automatic analysis'));
  await act(async()=>settle({symbol:'XAUUSD',timeframe:'M15',bias:{summary:'Stale analysis'}}));
  expect(screen.queryByText('Stale analysis')).toBeNull();expect(report).not.toHaveBeenCalled();
});

it('asks for daily candles and draws the previous day, week and month levels even with the other analysis off',async()=>{
  window.localStorage.removeItem('gd.chart.period-levels.v2');
  const hub=new Hub('local-levels-test');vi.spyOn(hub.session,'accessToken').mockResolvedValue('synthetic-token');
  const api=new Trading(hub);const report=vi.fn();
  const duration=900,boundary=Math.floor(Date.now()/1000/duration)*duration;
  const bars=Array.from({length:10},(_,index)=>({time:boundary+(index-9)*duration,open:10,high:11,low:9,close:10,volume:1}));
  const daily=[{time:1762732800,open:10,high:10.8,low:9.2,close:10,volume:1},{time:1762819200,open:10,high:10.6,low:9.4,close:10,volume:1}];
  const raw={login:1,server:'Synthetic',currency:'USD',balance:100,equity:100,timestamp_ms:Date.now(),positions:[],orders:[],
    specs:{XAUUSD:{digits:2,tick_size:0.01,tick_value:1,volume_min:0.01,volume_step:0.01,volume_max:100,point:0.01}},quotes:{}};
  const fetcher=vi.fn(async(input:RequestInfo|URL)=>{
    const url=new URL(String(input),'http://synthetic.local');const path=url.pathname;
    const body=path.endsWith('/bars')?(url.searchParams.get('tf')==='D1'?daily:bars):path.endsWith('/drawings')?[]:path.endsWith('/settings')?{markup:{}}:
      path.endsWith('/ranker')?{weights:[0.6,-1.2,1,1.5,0,0],bias:-1.5,samples:0}:{};
    return new Response(JSON.stringify(body));
  });vi.stubGlobal('fetch',fetcher);
  const level=(period:string,current:boolean,high:number,low:number,highTaken=false)=>({period,current,start:0,end:0,high,low,mid:(high+low)/2,high_taken:highTaken,low_taken:false});
  vi.mocked(computeChartMarkup).mockResolvedValue({symbol:'XAUUSD',timeframe:'M15',bias:{summary:'Analysis summary'},
    periods:[level('day',false,10.8,9.2,true),level('day',true,10.6,9.4),level('week',false,10.9,9.1),level('month',false,10.95,9.05)]});
  render(<BrokerChart api={api} state={stateDecoder(raw,'state')} report={report}/>);
  await waitFor(()=>expect(computeChartMarkup).toHaveBeenCalled());
  expect(vi.mocked(computeChartMarkup).mock.calls[0]?.[0].daily).toEqual(daily);
  expect(await screen.findByText('PDH 10.80 · taken')).toBeTruthy();
  expect(screen.getByText('PDM 10.00')).toBeTruthy();
  expect(screen.getByText('PWL 9.10')).toBeTruthy();
  expect(screen.getByText('PMH 10.95')).toBeTruthy();
  expect(screen.queryByText(/^CDH/)).toBeNull();
  // No level tag for the day still running (its high is 10.60); the axis itself has a round 10.60 label.
  expect(screen.queryByText(/\S 10\.60/)).toBeNull();
  expect(screen.getByText('10.60').getAttribute('text-anchor')).toBe('end');
  fireEvent.click(screen.getByLabelText('Automatic analysis'));
  await waitFor(()=>expect(screen.queryByText('Analysis summary')).toBeNull());
  expect(await screen.findByText('PDL 9.20')).toBeTruthy();
  fireEvent.click(screen.getByRole('switch',{name:'Previous month'}));
  await waitFor(()=>expect(screen.queryByText('PMH 10.95')).toBeNull());
  fireEvent.change(screen.getByLabelText('Labels'),{target:{value:'words'}});
  expect(await screen.findByText('Prev day low 9.20')).toBeTruthy();
  fireEvent.change(screen.getByLabelText('Day name'),{target:{value:'Yesterday'}});
  expect(await screen.findByText('Yesterday low 9.20')).toBeTruthy();
  fireEvent.click(screen.getAllByRole('radio',{name:'Green'})[0]!);
  const saved=JSON.parse(window.localStorage.getItem('gd.chart.period-levels.v2')!);
  expect(saved).toMatchObject({day:true,week:true,month:false,labels:'words',names:{day:'Yesterday'},colours:{day:'#22C55E'}});
  expect(report).not.toHaveBeenCalled();
  window.localStorage.removeItem('gd.chart.period-levels.v2');
});

it('offers the index CFDs and says so quietly when the account has not sent one',async()=>{
  const hub=new Hub('local-index-test');vi.spyOn(hub.session,'accessToken').mockResolvedValue('synthetic-token');
  const api=new Trading(hub);const report=vi.fn();
  const raw={login:1,server:'Synthetic',currency:'USD',balance:100,equity:100,timestamp_ms:Date.now(),positions:[],orders:[],
    specs:{XAUUSD:{digits:2,tick_size:0.01,tick_value:1,volume_min:0.01,volume_step:0.01,volume_max:100,point:0.01},
      'US500.r':{digits:1,tick_size:0.1,tick_value:1,volume_min:0.01,volume_step:0.01,volume_max:100,point:0.1}},quotes:{}};
  vi.stubGlobal('fetch',vi.fn(async(input:RequestInfo|URL)=>{
    const url=new URL(String(input),'http://synthetic.local');
    if (url.pathname.endsWith('/bars') && url.searchParams.get('symbol')==='GER40') return new Response(JSON.stringify({error:'unknown symbol'}),{status:404});
    return new Response(JSON.stringify(url.pathname.endsWith('/bars')||url.pathname.endsWith('/drawings')?[]:{}));
  }));
  vi.mocked(computeChartMarkup).mockResolvedValue({symbol:'XAUUSD',timeframe:'M15'});
  render(<BrokerChart api={api} state={stateDecoder(raw,'state')} report={report}/>);
  const market=screen.getByLabelText('Market') as HTMLSelectElement;
  expect([...market.options].map(o=>o.value)).toEqual(['XAUUSD','US500.r','NAS100','GER40']);
  fireEvent.change(market,{target:{value:'GER40'}});
  expect(await screen.findByText('This account has not sent GER40 prices yet.')).toBeTruthy();
  expect(market.value).toBe('GER40');
  expect(report).not.toHaveBeenCalled();
});
