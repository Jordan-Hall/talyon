import {expect, it} from 'vitest';
import {chartMarkets, indexSymbol, marketChoices} from './markets';
import {canonicalSymbol} from './alert-rules';

it('reads every broker name of the three indices as gd-core does', () => {
  expect(['SP500', 'US500.r', 'us500m', 'NAS100', 'US100', 'USTEC', 'GER40.cash', 'GER30'].map(indexSymbol))
    .toEqual(['SP500', 'SP500', 'SP500', 'NAS100', 'NAS100', 'NAS100', 'GER40', 'GER40']);
  expect(indexSymbol('XAUUSD')).toBeNull();
  expect(canonicalSymbol('US500.r')).toBe('SP500');
  expect(canonicalSymbol('XAUUSDm')).toBe('XAUUSD');
});
it('adds the indices a broker does not list, never twice', () => {
  expect(chartMarkets(['XAUUSD', 'BTCUSD'])).toEqual(['XAUUSD', 'BTCUSD', 'SP500', 'NAS100', 'GER40']);
  expect(chartMarkets(['XAUUSD', 'US500', 'NAS100.r'])).toEqual(['XAUUSD', 'US500', 'NAS100.r', 'GER40']);
  expect(marketChoices(['A', ''], ['A', 'B'])).toEqual(['A', 'B']);
});
