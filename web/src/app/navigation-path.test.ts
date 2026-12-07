import {describe, expect, it} from 'vitest';
import {currentNavigationPath, navigationHref} from './navigation-path';

describe('installed app navigation', () => {
  it('keeps dynamic routes in the bundled start document through reload', () => {
    const route = '/journal/entries/' + encodeURIComponent('é'.repeat(256));
    expect(navigationHref(route, 'isolated-app:')).toBe('/#' + route);
    expect(currentNavigationPath({protocol: 'isolated-app:', pathname: '/', hash: '#' + route})).toBe(route);
  });
  it('retains ordinary website paths and refuses external installed navigation', () => {
    expect(navigationHref('/trade', 'https:')).toBe('/trade');
    expect(currentNavigationPath({protocol: 'https:', pathname: '/trade', hash: '#other'})).toBe('/trade');
    for (const path of ['https://outside.test', '//outside.test', '/\\outside', '/trade#other', '/trade\n']) {
      expect(() => navigationHref(path, 'isolated-app:')).toThrow();
      expect(currentNavigationPath({protocol: 'isolated-app:', pathname: '/', hash: '#' + path})).toBe('/');
    }
  });
});
