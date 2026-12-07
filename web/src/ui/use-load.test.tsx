import {useState} from 'react';
import {afterEach, expect, it, vi} from 'vitest';
import {act, cleanup, fireEvent, render, screen} from '@testing-library/react';
import {useLoad} from './ui';
afterEach(cleanup);

function Draft() {
  const [note, setNote] = useState('');
  return <input aria-label="Drawing draft" value={note} onChange={event => setNote(event.target.value)} />;
}
function Harness({load}: {load: (id: number) => Promise<number>}) {
  const [id, setId] = useState(1);
  const [state, reload] = useLoad(() => load(id), [id], true);
  return <><button onClick={reload}>Reload</button><button onClick={() => setId(2)}>Other chart</button>
    {state.state === 'ready' ? <><span>Version {state.value}</span><Draft /></> : state.state === 'loading' ? <span>Loading chart</span> : <span role="alert">{state.message}</span>}
  </>;
}

it('retains unfinished drawing input during a same-chart reload and after fresh data arrives', async () => {
  let deliver: ((version: number) => void) | undefined;
  const load = vi.fn<() => Promise<number>>().mockResolvedValueOnce(1).mockImplementation(() => new Promise(resolve => { deliver = resolve; }));
  render(<Harness load={load} />);
  await screen.findByText('Version 1');
  fireEvent.change(screen.getByLabelText('Drawing draft'), {target: {value: 'Unfinished support level'}});
  fireEvent.click(screen.getByText('Reload'));
  expect(screen.getByLabelText('Drawing draft')).toHaveProperty('value', 'Unfinished support level');
  await act(async () => { deliver?.(2); });
  await screen.findByText('Version 2');
  expect(screen.getByLabelText('Drawing draft')).toHaveProperty('value', 'Unfinished support level');
});

it('clears the old draft when changing charts or losing access', async () => {
  let fail: ((error: Error) => void) | undefined;
  const load = vi.fn<() => Promise<number>>().mockResolvedValueOnce(1).mockImplementation(() => new Promise((_resolve, reject) => { fail = reject; }));
  render(<Harness load={load} />);
  await screen.findByText('Version 1');
  fireEvent.change(screen.getByLabelText('Drawing draft'), {target: {value: 'Old chart'}});
  fireEvent.click(screen.getByText('Other chart'));
  expect(screen.queryByLabelText('Drawing draft')).toBeNull();
  expect(screen.getByText('Loading chart')).toBeTruthy();
  await act(async () => { fail?.(new Error('Access revoked')); });
  expect(await screen.findByRole('alert')).toBeTruthy();
  expect(screen.queryByLabelText('Drawing draft')).toBeNull();
});
