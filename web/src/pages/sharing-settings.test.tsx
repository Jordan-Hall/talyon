import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { Hub } from '../api/hub';
import { Markup, type SharedChart } from '../api/markup';
import { HubError } from '../api/http';
import { AppProvider } from '../app/context';
import { SharedChartsPage } from './markup';

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const user = {id:1,tenant_id:'tmt',email:'sam@example.com',name:'Sam',role:'customer',provider:false, must_change_password: false};
const chart: SharedChart = {id:7,owner:{id:1,name:'Sam'},symbol:'XAUUSD',timeframe:'M15',visibility:'private',live:false,version:1,copying:false};
function setup(initial: SharedChart = chart, initialProviders: Awaited<ReturnType<Markup['providers']>> = []) {
  const hub = new Hub('tmt');
  const signIn = () => hub.session.accept({access_token:'access',access_expires_in:900,refresh_token:'refresh',refresh_expires_in:86400,user});
  signIn();
  let latest = initial;
  let notify = () => {};
  const catalogue = vi.spyOn(Markup.prototype,'charts').mockResolvedValue([chart]);
  const providers = vi.spyOn(Markup.prototype,'providers').mockResolvedValue(initialProviders);
  const detail = vi.spyOn(Markup.prototype,'chart').mockImplementation(async () => ({chart:latest,version:latest.version,copying:false,drawings:[]}));
  const save = vi.spyOn(Markup.prototype,'updateChart').mockImplementation(async (_id,body,version) => { latest={...latest,...body,version:version+1}; return {chart:latest}; });
  vi.spyOn(Markup.prototype,'watchMarkups').mockImplementation(callback => {notify=callback; return () => {};});
  vi.stubGlobal('fetch',vi.fn(async () => new Response('{}')));
  render(<AppProvider hub={hub} brand={{id:'tmt',name:'TMT',accent:'#3366FF',logo_url:null,registration:'closed'}}><SharedChartsPage /></AppProvider>);
  return {hub,signIn,catalogue,providers,detail,save,change:(value:SharedChart)=>{latest=value;notify();},latest:()=>latest};
}
async function open() {
  fireEvent.click(await screen.findByRole('button',{name:'XAUUSD · M15 · Sam'}));
  const form=await screen.findByRole('form',{name:'Chart sharing settings'});
  return within(form);
}
it('reviews actual detail sharing metadata and writes its version instead of a stale catalogue row',async () => {
  const fixture=setup({...chart,visibility:'brand',live:true,version:3});
  const sharing=await open();
  expect(sharing.getByLabelText('Visible to')).toHaveProperty('value','brand');
  expect(sharing.getByLabelText('Stream changes live')).toHaveProperty('checked',true);
  fireEvent.change(sharing.getByLabelText('Visible to'),{target:{value:'private'}});
  fireEvent.click(sharing.getByRole('button',{name:'Save sharing settings'}));
  await waitFor(()=>expect(fixture.save).toHaveBeenCalledWith(7,{visibility:'private',live:true,timeframe:'M15'},3));
});
it('preserves sharing and drawing drafts until explicit latest review, including a delayed conflict refresh',async () => {
  const fixture=setup(); const sharing=await open();
  const price=await screen.findByLabelText('First price'); fireEvent.change(price,{target:{value:'4390'}});
  fireEvent.change(sharing.getByLabelText('Visible to'),{target:{value:'followers'}});
  fixture.change({...chart,visibility:'brand',version:2});
  await sharing.findByRole('button',{name:'Review latest sharing settings'});
  expect(sharing.getByLabelText('Visible to')).toHaveProperty('value','followers');
  expect(sharing.getByRole('button',{name:'Save sharing settings'})).toHaveProperty('disabled',true);
  fireEvent.click(sharing.getByRole('button',{name:'Review latest sharing settings'}));
  expect(sharing.getByLabelText('Visible to')).toHaveProperty('value','brand'); expect(price).toHaveProperty('value','4390');
  const fresh:SharedChart={...chart,visibility:'followers',live:true,version:3};
  let finishRead: (value:Awaited<ReturnType<Markup['chart']>>)=>void=()=>{};
  fixture.detail.mockImplementationOnce(()=>new Promise(resolve=>{finishRead=resolve;}));
  fixture.save.mockRejectedValueOnce(new HubError(409,'chart changed; refresh and review'));
  const readsBefore=fixture.detail.mock.calls.length;
  fireEvent.click(sharing.getByRole('button',{name:'Save sharing settings'}));
  await sharing.findByText('Chart changed; refresh and review.');
  expect(sharing.getByRole('button',{name:'Review latest sharing settings'})).toHaveProperty('disabled',true);
  // The conflict refresh starts in an effect after the error renders; finish it only once it is in flight.
  await waitFor(()=>expect(fixture.detail.mock.calls.length).toBeGreaterThan(readsBefore));
  finishRead({chart:fresh,version:3,copying:false,drawings:[]});
  await waitFor(()=>expect(sharing.getByRole('button',{name:'Review latest sharing settings'})).toHaveProperty('disabled',false));
  fireEvent.click(sharing.getByRole('button',{name:'Review latest sharing settings'}));
  expect(sharing.getByLabelText('Visible to')).toHaveProperty('value','followers'); expect(sharing.getByLabelText('Stream changes live')).toHaveProperty('checked',true);
  expect(price).toHaveProperty('value','4390'); expect(sharing.queryByText('Chart changed; refresh and review.')).toBeNull();
  fireEvent.click(sharing.getByRole('button',{name:'Save sharing settings'}));
  await waitFor(()=>expect(fixture.save).toHaveBeenLastCalledWith(7,{visibility:'followers',live:true,timeframe:'M15'},3));
});
it.each(['session changes','access is revoked'])('discards awaited sharing results when %s',async reason => {
  const fixture=setup(); const sharing=await open();
  let finish: (value:{chart:SharedChart})=>void=()=>{};
  fixture.save.mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve;}));
  fireEvent.click(sharing.getByRole('button',{name:'Save sharing settings'}));
  await waitFor(()=>expect(fixture.save).toHaveBeenCalledOnce());
  if(reason==='session changes') fixture.signIn();
  else {fixture.detail.mockRejectedValueOnce(new HubError(403,'Access revoked'));fixture.change(chart);}
  await waitFor(()=>expect(screen.queryByRole('form',{name:'Chart sharing settings'})).toBeNull());
  const reads=fixture.detail.mock.calls.length;
  finish({chart:{...chart,visibility:'brand',version:2}});
  await waitFor(()=>expect(fixture.save).toHaveResolved());
  expect(fixture.detail.mock.calls.length).toBe(reads);
  expect(screen.queryByRole('form',{name:'Chart sharing settings'})).toBeNull();
});
it('refreshes newly eligible charts immediately after following a provider',async () => {
  const fixture=setup(chart,[{id:2,name:'Taylor',charts:1,following:false}]);
  const follow=vi.spyOn(Markup.prototype,'follow').mockImplementation(async ()=>{
    fixture.providers.mockResolvedValue([{id:2,name:'Taylor',charts:1,following:true}]);
    fixture.catalogue.mockResolvedValue([chart,{...chart,id:8,owner:{id:2,name:'Taylor'},visibility:'followers'}]);
    return {};
  });
  fireEvent.click(await screen.findByRole('button',{name:'Follow'}));
  await screen.findByRole('button',{name:'XAUUSD · M15 · Taylor'});
  expect(follow).toHaveBeenCalledWith(2,true); expect(screen.getByRole('button',{name:'Unfollow'})).toBeTruthy();
});
