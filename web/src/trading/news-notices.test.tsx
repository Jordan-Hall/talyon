import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { NewsNotices, NewsReleaseNotices, newsNoticesFor, newsRelease, useNewsNotices } from './news-notices';

afterEach(() => { cleanup(); vi.unstubAllGlobals(); });
const release = { release_id: `news-${'a'.repeat(64)}`, scheduled_ts: 1000, title: 'CPI', currency: 'USD', importance: 'high', actual: '3.6', forecast: '3.2', previous: '3.0' };
describe('in-page economic release notices', () => {
  it('accepts current and legacy events while dropping malformed payloads', () => {
    expect(newsRelease(release)).toEqual(release);
    const { release_id: _id, scheduled_ts: _scheduled, ...legacy } = release;
    expect(newsRelease(legacy)).toMatchObject({ release_id: null, scheduled_ts: null });
    for (const malformed of [null, { ...release, actual: 3.6 }, { ...release, importance: 'urgent' }, { ...release, release_id: 'not-an-id' }, { ...release, scheduled_ts: Infinity }, { ...release, scheduled_ts: 0 }, { ...release, scheduled_ts: -1 }, { ...release, scheduled_ts: 8_640_000_000_001 }, { ...release, release_id: '' }, { ...release, release_id: null }, { ...release, scheduled_ts: null }, { ...legacy, release_id: release.release_id }, { ...legacy, scheduled_ts: release.scheduled_ts }, { ...legacy, release_id: undefined, scheduled_ts: undefined }]) expect(newsRelease(malformed)).toBeNull();
  });
  it('requires opt-in, filters importance and does not replay already observed releases', () => {
    const store = new NewsNotices(); store.receive(release);
    expect(store.getSnapshot().notices).toEqual([]);
    store.configure(true, 'high'); store.receive(release);
    expect(store.getSnapshot().notices).toEqual([]);
    store.receive({ ...release, release_id: `news-${'b'.repeat(64)}`, importance: 'low' });
    expect(store.getSnapshot().notices).toEqual([]);
    store.configure(true, 'medium_high');
    store.receive({ ...release, release_id: `news-${'c'.repeat(64)}`, importance: 'medium' });
    expect(store.getSnapshot().notices.length).toBe(1);
    store.configure(true, 'all');
    store.receive({ ...release, release_id: `news-${'d'.repeat(64)}`, importance: 'low' });
    expect(store.getSnapshot().notices.length).toBe(2);
    store.configure(true, 'high'); expect(store.getSnapshot().notices).toEqual([]);
  });
  it('deduplicates stable identities, revised figures and 513-release reconnect bursts', () => {
    const store = new NewsNotices(); store.configure(true, 'all');
    const changed = vi.fn(); store.subscribe(changed);
    const burst = Array.from({ length: 513 }, (_, index) => ({ ...release, release_id: `news-${index.toString(16).padStart(64, '0')}` }));
    for (const item of burst) store.receive(item);
    expect(changed).toHaveBeenCalledTimes(513);
    for (const item of burst) store.receive({ ...item, actual: 'revised' });
    expect(changed).toHaveBeenCalledTimes(513); expect(store.getSnapshot().notices.length).toBe(5);
    const latest = store.getSnapshot().notices[0]; if (!latest) throw new Error('Missing notice');
    store.dismiss(latest.key); store.receive(burst[512]);
    expect(store.getSnapshot().notices.length).toBe(4);
    store.receive({ ...release, release_id: `news-${'f'.repeat(64)}`, scheduled_ts: 2001 });
    const beforeReplay = store.getSnapshot(); store.receive(burst[0]);
    expect(store.getSnapshot()).toBe(beforeReplay);
  });
  it('keeps dedup within the same account/sign-in and isolates broker mode and new sign-ins', () => {
    const context = {}; const first = newsNoticesFor(context, 'brand/member/broker/demo');
    first.configure(true, 'all'); first.receive(release);
    expect(newsNoticesFor(context, 'brand/member/broker/demo')).toBe(first);
    const different = newsNoticesFor(context, 'brand/member/broker/real'); different.configure(true, 'all'); different.receive(release);
    expect(different.getSnapshot().notices.length).toBe(1); expect(different).not.toBe(first);
    const signedInAgain = newsNoticesFor({}, 'brand/member/broker/demo'); expect(signedInAgain.getSnapshot().enabled).toBe(false);
  });
  it('expires legacy fingerprints and keeps settings/display actions entirely local', () => {
    let now = 1; const store = new NewsNotices(() => now); store.configure(true, 'all');
    const { release_id: _id, scheduled_ts: _scheduled, ...legacy } = release;
    store.receive(legacy); store.receive(legacy); expect(store.getSnapshot().notices.length).toBe(1);
    now += 24 * 60 * 60 * 1000 + 1; store.receive(legacy);
    expect(store.getSnapshot().notices.length).toBe(2);
    const fetch = vi.fn(); vi.stubGlobal('fetch', fetch);
    const context = {};
    function Panel() { const news = useNewsNotices(context, 'one'); return <NewsReleaseNotices store={news.store} snapshot={news.snapshot} />; }
    render(<Panel />);
    fireEvent.click(screen.getByLabelText('Show in-page release notices'));
    fireEvent.change(screen.getByLabelText('Importance'), { target: { value: 'all' } });
    act(() => newsNoticesFor(context, 'one').receive(release));
    expect(screen.getByText('CPI')).toBeTruthy(); expect(screen.getByText('Actual 3.6')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss CPI' }));
    expect(screen.queryByText('CPI')).toBeNull(); expect(fetch).not.toHaveBeenCalled();
  });
});
