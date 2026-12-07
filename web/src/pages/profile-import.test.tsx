import {afterEach, expect, it, vi} from 'vitest';
import {act, cleanup, fireEvent, render, screen, waitFor} from '@testing-library/react';
import {Admin} from '../api/admin';
import {Hub} from '../api/hub';
import {BrokerProfileImport} from './profile-import';

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

it('a cancelled file read cannot replace a newer selection or keep the picker locked', async () => {
  const admin = new Admin(new Hub('tmt'));
  const catalogue = vi.spyOn(admin, 'profiles').mockResolvedValue([]);
  let finish: (bytes: ArrayBuffer) => void = () => {};
  const deferred = new Promise<ArrayBuffer>(resolve => { finish = resolve; });
  const source = (server: string) => JSON.stringify({server,address:'broker.test:443',client_build:6182,server_build:6000,environment:'opaque'});
  const old = Object.assign(new File([source('Old')], 'old.json'), {arrayBuffer: () => deferred});
  render(<BrokerProfileImport admin={admin} onImported={vi.fn()} />);
  fireEvent.change(screen.getByLabelText('Profile exported by the desk'), {target:{files:[old]}});
  await screen.findByText('Reading and reviewing profile…');
  const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
  fireEvent(document, new Event('visibilitychange'));
  visibility.mockReturnValue('visible');
  const bytes = new TextEncoder().encode(source('New'));
  const fresh = Object.assign(new File([source('New')], 'new.json'), {arrayBuffer: async () => bytes.buffer});
  fireEvent.change(screen.getByLabelText('Profile exported by the desk'), {target:{files:[fresh]}});
  await screen.findByRole('heading', {name:'New'});
  await act(async () => { finish(new TextEncoder().encode(source('Old')).buffer); await deferred; });
  expect(screen.getByRole('heading', {name:'New'})).toBeTruthy();
  expect(screen.queryByRole('heading', {name:'Old'})).toBeNull();
  expect(catalogue).toHaveBeenCalledTimes(1);
});

it('discards an unconfirmed review when the tab is hidden', async () => {
  const admin = new Admin(new Hub('tmt'));
  vi.spyOn(admin, 'profiles').mockResolvedValue([]);
  const change = vi.spyOn(admin, 'change');
  render(<BrokerProfileImport admin={admin} onImported={vi.fn()} />);
  const source = JSON.stringify({server:'Broker Live',address:'broker.test:443',client_build:6182,server_build:6000,environment:'opaque'});
  const bytes = new TextEncoder().encode(source);
  const file = Object.assign(new File([source], 'profile.json'), {arrayBuffer: async () => bytes.buffer});
  fireEvent.change(screen.getByLabelText('Profile exported by the desk'), {target:{files:[file]}});
  await screen.findByRole('button', {name:'Confirm import'});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
  fireEvent(document, new Event('visibilitychange'));
  expect(screen.queryByRole('button', {name:'Confirm import'})).toBeNull();
  expect(screen.getByText('Choose and review the profile again after returning to the desk.')).toBeTruthy();
  expect(change).not.toHaveBeenCalled();
});

it('discards a review when the admin context changes', async () => {
  const admin = new Admin(new Hub('tmt'));
  vi.spyOn(admin, 'profiles').mockResolvedValue([]);
  const view = render(<BrokerProfileImport admin={admin} onImported={vi.fn()} />);
  const source = JSON.stringify({server:'Broker Live',address:'broker.test:443',client_build:6182,server_build:6000,environment:'opaque'});
  const bytes = new TextEncoder().encode(source);
  const file = Object.assign(new File([source], 'profile.json'), {arrayBuffer: async () => bytes.buffer});
  fireEvent.change(screen.getByLabelText('Profile exported by the desk'), {target:{files:[file]}});
  await screen.findByRole('button', {name:'Confirm import'});
  view.rerender(<BrokerProfileImport admin={new Admin(new Hub('talyon'))} onImported={vi.fn()} />);
  expect(screen.queryByRole('button', {name:'Confirm import'})).toBeNull();
  expect(screen.queryByRole('heading', {name:'Broker Live'})).toBeNull();
});

it('shows the replacement version and submits that reviewed version without silently refreshing it', async () => {
  const admin = new Admin(new Hub('tmt'));
  const catalogue = vi.spyOn(admin, 'profiles').mockResolvedValue([{server:'Broker Live',broker:'Broker',updated_ms:1000,updated_by:7}]);
  const change = vi.spyOn(admin, 'change').mockRejectedValue(new Error('conflict'));
  const reload = vi.fn();
  render(<BrokerProfileImport admin={admin} onImported={reload} />);
  const source = {address:'broker.test:443',broker:'Broker',password:'private',profile:{client_build:6182,server_build:6000,environment:'opaque',account:{server:'Broker Live',login:123,password:'private'}}};
  const bytes = new TextEncoder().encode(JSON.stringify(source));
  const file = Object.assign(new File([JSON.stringify(source)], 'profile.json', {type:'application/json'}), {arrayBuffer: async () => bytes.buffer});
  fireEvent.change(screen.getByLabelText('Profile exported by the desk'), {target:{files:[file]}});
  await screen.findByRole('button', {name:'Confirm replacement'});
  expect(screen.getByRole('heading', {name:'Broker Live'})).toBeTruthy();
  catalogue.mockResolvedValue([{server:'Broker Live',broker:'New',updated_ms:2000,updated_by:8}]);
  fireEvent.click(screen.getByRole('button', {name:'Confirm replacement'}));
  await waitFor(() => expect(change).toHaveBeenCalledWith('/v1/admin/native-profiles?expected_updated_ms=1000', {
    server:'Broker Live',broker:'Broker',address:'broker.test:443',client_build:6182,server_build:6000,environment:'opaque',
  }));
  await screen.findByText('Import was not confirmed. Refresh the catalogue and choose the file again.');
  expect(catalogue).toHaveBeenCalledTimes(1);
  expect(reload).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole('button', {name:'Confirm replacement'})).toBeNull();
});
