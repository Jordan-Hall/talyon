import {StrictMode} from 'react';
import {act, cleanup, render} from '@testing-library/react';
import {afterEach, expect, it, vi} from 'vitest';
import type {AppState} from '../app/context';
import type {LocalAccountPanel} from '../components/LocalAccountPanel';
import {LocalTradingPage} from './trading-local';

let app: AppState;
const signals: AbortSignal[] = [];
vi.mock('../app/context', () => ({useApp: () => app}));
vi.mock('../components/LocalAccountPanel', () => ({
  LocalAccountPanel: (props: Parameters<typeof LocalAccountPanel>[0]) => {
    signals.push(props.sessionSignal);
    return <p>Local connection form</p>;
  },
}));
afterEach(() => {cleanup(); signals.length = 0;});

it('retires the local owner immediately on session replacement and survives StrictMode setup', () => {
  const member = {id: 1, tenant_id: 'tmt', email: 'sam@example.com', name: 'Sam', role: 'customer'};
  const listeners = new Set<(value: typeof member | null) => void>();
  const session = {
    currentUser: member,
    reviewContext: {},
    subscribe: (listener: (value: typeof member | null) => void) => {
      listeners.add(listener);
      return () => {listeners.delete(listener);};
    },
  };
  app = {hub: {session}, user: member, brand: {name: "TMT"}} as unknown as AppState;
  const view = render(<StrictMode><LocalTradingPage/></StrictMode>);
  const first = signals.at(-1)!;
  expect(first.aborted).toBe(false);
  act(() => {
    session.reviewContext = {};
    for (const listener of listeners) listener(member);
  });
  expect(first.aborted).toBe(true);
  view.rerender(<StrictMode><LocalTradingPage/></StrictMode>);
  const second = signals.at(-1)!;
  expect(second).not.toBe(first);
  expect(second.aborted).toBe(false);
  view.unmount();
  expect(second.aborted).toBe(true);
});
