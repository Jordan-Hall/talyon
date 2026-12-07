import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react';
import {afterEach,beforeEach,expect,it,vi} from 'vitest';
import {LocalAccountPanel} from './LocalAccountPanel';
import {LocalAccountProvider,type LocalAccountConnectors} from '../api/local-account-provider';
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();});beforeEach(()=>{vi.spyOn(document,'visibilityState','get').mockReturnValue('visible');});
function fixture(){const native:LocalAccountConnectors['native']=vi.fn(async()=>{throw new Error('PRIVATE-PASSWORD');});const webterminal:LocalAccountConnectors['webterminal']=vi.fn(async()=>{throw new Error('PRIVATE-PASSWORD');});const provider=new LocalAccountProvider({native,webterminal});const session=new AbortController();render(<LocalAccountPanel provider={provider} sessionSignal={session.signal}/>);return {provider,session,native,webterminal};}
it('requires explicit engine selection and clears the password before selected local connection',async()=>{const {native,webterminal}=fixture();expect(screen.queryByLabelText('MT5 password')).toBeNull();fireEvent.change(screen.getByLabelText('Connection'),{target:{value:'mt5-webterminal'}});fireEvent.change(screen.getByLabelText('Account number'),{target:{value:'18446744073709551615'}});fireEvent.change(screen.getByLabelText('MT5 password'),{target:{value:'PRIVATE-PASSWORD'}});fireEvent.change(screen.getByLabelText('Web terminal address'),{target:{value:'wss://broker.example/ws'}});fireEvent.change(screen.getByLabelText('Server'),{target:{value:'Demo'}});fireEvent.click(screen.getByRole('button',{name:'Log in'}));await waitFor(()=>expect(webterminal).toHaveBeenCalledTimes(1));expect(native).not.toHaveBeenCalled();expect((screen.getByLabelText('MT5 password') as HTMLInputElement).value).toBe('');expect(screen.queryByText('PRIVATE-PASSWORD')).toBeNull();expect(screen.getByText('Your MT5 password stays in this browser and is never sent to our servers.')).toBeTruthy();});
it('foreground loss clears all transient secret fields and disconnects the owner',async()=>{const {provider}=fixture();fireEvent.change(screen.getByLabelText('Connection'),{target:{value:'mt5-native'}});fireEvent.change(screen.getByLabelText('MT5 password'),{target:{value:'PRIVATE-PASSWORD'}});fireEvent.change(screen.getByLabelText('One-time code, if required'),{target:{value:'654321'}});fireEvent.change(screen.getByLabelText('Connection settings'),{target:{value:'PRIVATE-PROFILE'}});vi.spyOn(document,'visibilityState','get').mockReturnValue('hidden');act(()=>{document.dispatchEvent(new Event('visibilitychange'));});expect((screen.getByLabelText('MT5 password') as HTMLInputElement).value).toBe('');expect((screen.getByLabelText('One-time code, if required') as HTMLInputElement).value).toBe('');expect((screen.getByLabelText('Connection settings') as HTMLTextAreaElement).value).toBe('');expect(provider.state.kind).toBe('disconnected');});
it('session abort clears passwords and blocks subsequent connection submission',async()=>{const {session,native}=fixture();fireEvent.change(screen.getByLabelText('Connection'),{target:{value:'mt5-native'}});fireEvent.change(screen.getByLabelText('Account number'),{target:{value:'17'}});fireEvent.change(screen.getByLabelText('MT5 password'),{target:{value:'PRIVATE-PASSWORD'}});act(()=>session.abort());fireEvent.click(screen.getByRole('button',{name:'Log in'}));expect(native).not.toHaveBeenCalled();expect((screen.getByLabelText('MT5 password') as HTMLInputElement).value).toBe('');});

it('reads the selected WebTerminal timeframe directly and retains the submitted range while pending', async () => {
  const snapshot = {engine:'mt5-webterminal',account:{schema_version:1,login:'17',configured_server:'Demo',observed_server:'Demo',balance:75,reported_equity:75,currency:'USD',leverage:100,timezone_shift_seconds:0,daylight_mode:0,freshness:'not-established',book_completeness:'unknown'},loginBook:{state:'not-read'},liveBook:{state:'awaiting-seed',schema_version:1,queued_observations:0},catalog:{state:'not-read'},quotes:{state:'not-observed'},authority:{execution:'unavailable',serverIdentity:'reported-unverified',bookCompleteness:'unknown',liveFreshness:'not_established'}} satisfies ReturnType<import('../api/browser-webterminal-runtime').BrowserWebTerminalReadRuntime['readState']>;
  let complete = () => {}, end = () => {};
  const readHistory = vi.fn(async (options: Parameters<import('../api/browser-webterminal-runtime').BrowserWebTerminalReadRuntime['readHistory']>[0]) => {
    await new Promise<void>(resolve => {complete = resolve;});
    return {login:'17',configured_server:'Demo',observed_server:'Demo',interval:{fromServerSeconds:options.fromServerSeconds,toServerSeconds:options.toServerSeconds},history:{schema_version:1,source:'webterminal-history',requested_symbol:options.symbol,requested_timeframe:options.timeframe,closure:'not-established',freshness:'not-established',candles:[{server_seconds:'10',open:1,high:2,low:0,close:1,volume_units:'0'}]}} satisfies Awaited<ReturnType<import('../api/browser-webterminal-runtime').BrowserWebTerminalReadRuntime['readHistory']>>;
  });
  const webterminal: LocalAccountConnectors['webterminal'] = async () => ({readState:()=>structuredClone(snapshot),readHistory,events:()=>new Promise<void>(resolve=>{end=resolve;}),close:()=>{end();}});
  const provider = new LocalAccountProvider({native:async()=>{throw new Error('Wrong connector');},webterminal});
  const network = vi.fn(async()=>{throw new Error('Unexpected Hub request');});
  vi.stubGlobal('fetch',network);
  render(<LocalAccountPanel provider={provider} sessionSignal={new AbortController().signal} />);
  await act(async()=>provider.connect({engine:'mt5-webterminal',options:{endpoint:'wss://broker.example/ws',server:'Demo',login:'17',password:'test-only'}}));
  fireEvent.change(screen.getByLabelText('Broker market'),{target:{value:'XAUUSD'}});
  fireEvent.change(screen.getByLabelText('Timeframe'),{target:{value:'H4'}});
  fireEvent.change(screen.getByLabelText('Start broker seconds'),{target:{value:'10'}});
  fireEvent.change(screen.getByLabelText('End broker seconds'),{target:{value:'100'}});
  fireEvent.click(screen.getByRole('button',{name:'Read broker candles'}));
  await waitFor(()=>expect(readHistory).toHaveBeenCalledTimes(1));
  expect(readHistory.mock.calls[0]?.[0]).toMatchObject({symbol:'XAUUSD',timeframe:'H4',fromServerSeconds:10,toServerSeconds:100});
  fireEvent.change(screen.getByLabelText('Broker market'),{target:{value:'BTCUSD'}});
  fireEvent.change(screen.getByLabelText('Timeframe'),{target:{value:'D1'}});
  expect(screen.getByLabelText('Broker market')).toHaveProperty('value','XAUUSD');
  expect(screen.getByLabelText('Timeframe')).toHaveProperty('value','H4');
  await act(async()=>complete());
  await screen.findByText('XAUUSD · H4');
  expect(network).not.toHaveBeenCalled();
});
