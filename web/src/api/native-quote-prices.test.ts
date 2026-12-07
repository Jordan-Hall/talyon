import {expect, it} from 'vitest';
import {nativeQuotePrices} from './native-quote-prices';

const side = (raw_integer: string) => ({raw_integer, server_seconds:'1700000000',raw_millisecond_component:null});
const packet = (price: unknown, bid='12300', ask='12400') => ({schema_version:1,source:'native-catalog-and-quotes',freshness:'not-established',
  clock:'broker-reported-not-normalized',catalog_identities_count:1,quotes:[{symbol_id:7,symbol:'X',digits:2,bid_observation:side(bid),ask_observation:side(ask),
    last_server_seconds:'1700000000',last_raw_millisecond_component:null,last_command:50,price}]});
it('requires prices to match exact raw integers and distinguishes unavailable, zero and crossed values', () => {
  expect(nativeQuotePrices(packet({state:'quoted',bid:123,ask:124}),'').quotes[0]?.price.state).toBe('quoted');
  expect(() => nativeQuotePrices(packet({state:'quoted',bid:124,ask:124}),'')).toThrow();
  expect(nativeQuotePrices(packet({state:'nonpositive',bid:0,ask:124},'0'),'').quotes[0]?.price.state).toBe('nonpositive');
  expect(nativeQuotePrices(packet({state:'crossed',bid:125,ask:124},'12500'),'').quotes[0]?.price.state).toBe('crossed');
  expect(nativeQuotePrices(packet({state:'precision-unavailable'},'9223372036854775807'),'').quotes[0]?.price.state).toBe('precision-unavailable');
  expect(() => nativeQuotePrices(packet({state:'quoted',bid:Number('9223372036854775807')/100,ask:124},'9223372036854775807'),'')).toThrow();
  const missing = packet({state:'awaiting-both-sides'});
  expect(nativeQuotePrices({...missing,quotes:missing.quotes.map(row=>({...row,ask_observation:null}))},'').quotes[0]?.price.state).toBe('awaiting-both-sides');
  expect(() => nativeQuotePrices({...missing,quotes:[...missing.quotes,...missing.quotes]},'')).toThrow();
});
