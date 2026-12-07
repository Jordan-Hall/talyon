import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {afterEach,expect,it,vi} from 'vitest';
import {LocalCandleChart,localCandleGeometry} from './LocalCandleChart';
import {computeChartStudy} from '../wasm/studies';
vi.mock('../wasm/studies', async importOriginal => ({...await importOriginal<typeof import('../wasm/studies')>(), computeChartStudy: vi.fn()}));
const bar=(time:string,price=1)=>({server_seconds:time,open:price,high:price+1,low:price-1,close:price,volume_units:'9007199254740993'});
afterEach(() => {cleanup(); vi.resetAllMocks();});
it('plots only the latest bounded returned window with actual broker-time gaps',()=>{const result=localCandleGeometry(Array.from({length:170},(_,index)=>bar(String(index===169?1000:index))));expect(result.kind).toBe('ready');if(result.kind!=='ready')throw new Error('Expected chart');expect(result.count).toBe(160);expect(result.first).toBe('10');expect(result.last).toBe('1000');expect(result.positions[1]?.x).toBeLessThan(52);expect(result.positions[159]?.x).toBe(790);});
it('refuses malformed, unordered and unsafe times while preserving finite negative/extreme prices',()=>{expect(localCandleGeometry([bar('9007199254740993')]).kind).toBe('invalid');expect(localCandleGeometry([bar('1'),bar('1')]).kind).toBe('invalid');expect(localCandleGeometry([{...bar('1'),open:NaN}]).kind).toBe('invalid');const result=localCandleGeometry([{...bar('-9007199254740991'),open:-Number.MAX_VALUE,high:Number.MAX_VALUE,low:-Number.MAX_VALUE,close:0},bar('9007199254740991',-10)]);expect(result.kind).toBe('ready');if(result.kind==='ready')expect(result.positions.every(position=>[position.x,position.open,position.close,position.high,position.low].every(Number.isFinite))).toBe(true);});
it('labels returned broker seconds without claiming UTC, closure or freshness',()=>{const history={engine:'mt5-webterminal',value:{history:{schema_version:1,source:'webterminal-history',requested_symbol:'EURUSD',requested_timeframe:'M1',closure:'not-established',freshness:'not-established',candles:[bar('10'),bar('100')]},login:'123',configured_server:'Broker',observed_server:'Broker',interval:{fromServerSeconds:10,toServerSeconds:100}}} satisfies Parameters<typeof LocalCandleChart>[0]['history'];render(<LocalCandleChart history={history}/>);expect(screen.getByRole('img').textContent).toContain('closure and freshness are not established');expect(screen.getByText('10')).toBeTruthy();expect(screen.getByText('100')).toBeTruthy();expect(screen.queryByText(/UTC/)).toBeNull();});


const historyFor = (candles: ReturnType<typeof bar>[]) => ({engine:'mt5-webterminal', value:{history:{schema_version:1,source:'webterminal-history',requested_symbol:'EURUSD',requested_timeframe:'M1',closure:'not-established',freshness:'not-established',candles},login:'123',configured_server:'Broker',observed_server:'Broker',interval:{fromServerSeconds:10,toServerSeconds:100}}} satisfies Parameters<typeof LocalCandleChart>[0]['history']);
it('shares local WASM overlay and pane results while preserving exact volume refusal', async () => {
  const candles = Array.from({length:22}, (_,index) => bar(String((index + 1) * 10), index % 2 ? 11 : 9));
  const closes = candles.map(candle => candle.close);
  vi.mocked(computeChartStudy).mockImplementation(async (kind, period) => ({kind, values: candles.map((_,index) => index < (kind === 'rsi' ? period : period - 1) ? null : kind === 'stddev' ? 1 : kind === 'rsi' ? 50 : 10)}));
  render(<LocalCandleChart history={historyFor(candles)} />);
  fireEvent.change(screen.getByLabelText('Price overlay'), {target:{value:'bollinger'}});
  fireEvent.change(screen.getByLabelText('Overlay period'), {target:{value:'22'}});
  fireEvent.change(screen.getByLabelText('Study pane'), {target:{value:'rsi'}});
  await screen.findByRole('img', {name:'RSI study pane'});
  expect(computeChartStudy).toHaveBeenCalledWith('sma',22,closes);
  expect(computeChartStudy).toHaveBeenCalledWith('stddev',22,closes);
  expect(computeChartStudy).toHaveBeenCalledWith('rsi',14,closes);
  const paths = Array.from(document.querySelectorAll('[aria-label="SMA study"] path'), node=>node.getAttribute('d'));
  expect(paths).toHaveLength(3);
  for (const [index, expected] of [150,250,50].entries()) {
    expect(paths[index]?.startsWith('M790,')).toBe(true);
    expect(Number(paths[index]?.split(',')[1])).toBeCloseTo(expected);
  }
  fireEvent.change(screen.getByLabelText('Study pane'), {target:{value:'volume'}});
  expect(screen.queryByRole('img', {name:'Volume study pane'})).toBeNull();
  expect(screen.getByText('Broker volume cannot be plotted exactly. Review the original returned values.')).toBeTruthy();
});
it('discards a study from replaced history and displays genuine zero broker volume', async () => {
  let settle: (value: Awaited<ReturnType<typeof computeChartStudy>>) => void = () => {};
  vi.mocked(computeChartStudy).mockImplementation(() => new Promise(resolve => {settle = resolve;}));
  const initial = historyFor([bar('10'), bar('100')]);
  const view = render(<LocalCandleChart history={initial} />);
  fireEvent.change(screen.getByLabelText('Price overlay'), {target:{value:'ema'}});
  await waitFor(() => expect(computeChartStudy).toHaveBeenCalledWith('ema',20,[1,1]));
  expect(screen.getByText('Calculating chart studies...')).toBeTruthy();
  const oldSettle = settle;
  view.rerender(<LocalCandleChart history={historyFor([{...bar('200', -10), volume_units:'0'}, {...bar('300', -10), volume_units:'2'}])} />);
  await waitFor(() => expect(computeChartStudy).toHaveBeenLastCalledWith('ema',20,[-10,-10]));
  await act(async () => oldSettle({kind:'ema',values:[1,1]}));
  expect(document.querySelector('[aria-label="EMA study"]')).toBeNull();
  expect(screen.getByText('Calculating chart studies...')).toBeTruthy();
  await act(async () => settle({kind:'ema',values:[-10,-10]}));
  expect(screen.queryByText('Calculating chart studies...')).toBeNull();
  expect(document.querySelector('[aria-label="EMA study"]')).not.toBeNull();
  fireEvent.change(screen.getByLabelText('Study pane'), {target:{value:'volume'}});
  const pane = screen.getByRole('img', {name:'Volume study pane'});
  expect(Array.from(pane.querySelectorAll('title'),node=>node.textContent)).toEqual(['0','2']);
  expect(Array.from(pane.querySelectorAll('rect'),node=>node.getAttribute('height'))).toEqual(['0','90']);
});

it('plots native tick volume without substituting real-volume counters', () => {
  const history = {engine:'mt5-native', value:{accountLogin:'123',profileServer:'Broker',requestedDate:{year:2026,month:10,day:3},history:{schema_version:1,source:'native-history',symbol:'EURUSD',timeframe:'M1',closure:'not-established',freshness:'not-established',candles:[{server_seconds:'10',open:1,high:2,low:0,close:1,tick_volume:'0',real_volume:'50',spread:1},{server_seconds:'100',open:1,high:2,low:0,close:1,tick_volume:'3',real_volume:'9007199254740993',spread:1}]}}} satisfies Parameters<typeof LocalCandleChart>[0]['history'];
  render(<LocalCandleChart history={history} />);
  fireEvent.change(screen.getByLabelText('Study pane'), {target:{value:'volume'}});
  const pane = screen.getByRole('img', {name:'Volume study pane'});
  expect(Array.from(pane.querySelectorAll('title'),node=>node.textContent)).toEqual(['0','3']);
  expect(computeChartStudy).not.toHaveBeenCalled();
});

it('navigates returned history and resets its viewport when broker history is replaced', () => {
  const initial=historyFor(Array.from({length:170},(_,index)=>bar(String(index))));
  const view=render(<LocalCandleChart history={initial}/>);
  expect(screen.getByText('Latest 160 of 170 returned candles')).toBeTruthy();
  expect(screen.getByText('10')).toBeTruthy();
  fireEvent.click(screen.getByRole('button',{name:'Earlier candles'}));
  expect(screen.getByText('Historical 160 of 170 returned candles')).toBeTruthy();
  expect(screen.getByText('0')).toBeTruthy();
  expect(screen.getByText('159')).toBeTruthy();
  expect(screen.getByRole('button',{name:'Earlier candles'}).hasAttribute('disabled')).toBe(true);
  fireEvent.click(screen.getByRole('button',{name:'Later candles'}));
  expect(screen.getByText('Latest 160 of 170 returned candles')).toBeTruthy();
  fireEvent.change(screen.getByLabelText('Visible candles'),{target:{value:'8'}});
  expect(screen.getByText('Latest 8 of 170 returned candles')).toBeTruthy();
  fireEvent.click(screen.getByRole('button',{name:'Earlier candles'}));
  expect(screen.getByText('Historical 8 of 170 returned candles')).toBeTruthy();
  view.rerender(<LocalCandleChart history={historyFor(Array.from({length:170},(_,index)=>bar(String(index+1000))))}/>);
  expect(screen.getByText('Latest 8 of 170 returned candles')).toBeTruthy();
  expect(screen.getByText('1162')).toBeTruthy();
  expect(screen.getByRole('button',{name:'Latest candles'}).hasAttribute('disabled')).toBe(true);
});
