import {useEffect, useRef, useState} from 'react';
import type {Admin} from '../api/admin';
import {readProfileUpload, type ProfileUpload} from '../api/profile-import';
import {ErrorNote} from '../ui/ui';

type Selection = {readonly kind: 'idle' | 'reading'} | {readonly kind: 'review' | 'sending'; readonly profile: ProfileUpload; readonly updatedMs: number | null} | {readonly kind: 'notice'; readonly message: string};

export function BrokerProfileImport({admin, onImported}: {readonly admin: Admin; readonly onImported: () => void}) {
  const [selection, setSelection] = useState<Selection>({kind: 'idle'});
  const [error, setError] = useState('');
  const phase = useRef(selection.kind);
  phase.current = selection.kind;
  const revision = useRef(0);
  const busy = useRef<number | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  useEffect(() => {
    ++revision.current; setSelection({kind: 'idle'}); setError('');
    busy.current = null;
    if (fileInput.current) fileInput.current.value = '';
    const hide = () => {
      if (document.visibilityState !== 'hidden' || (phase.current !== 'review' && phase.current !== 'reading')) return;
      ++revision.current;
      busy.current = null;
      setSelection({kind: 'idle'});
      setError('Choose and review the profile again after returning to the desk.');
      if (fileInput.current) fileInput.current.value = '';
    };
    document.addEventListener('visibilitychange', hide);
    return () => { ++revision.current; document.removeEventListener('visibilitychange', hide); };
  }, [admin]);
  const choose = async (file: File | undefined) => {
    if (busy.current !== null) return;
    const current = ++revision.current;
    setError('');
    if (!file) { setSelection({kind: 'idle'}); return; }
    busy.current = current; setSelection({kind: 'reading'});
    try {
      const profile = await readProfileUpload(file);
      if (current !== revision.current) return;
      const existing = (await admin.profiles()).find(row => row.server === profile.server);
      if (current === revision.current) setSelection({kind: 'review', profile, updatedMs: existing?.updated_ms ?? null});
    } catch (failure) {
      if (current === revision.current) { setSelection({kind: 'idle'}); setError(failure instanceof Error ? failure.message : 'Cannot review this file.'); }
    } finally { if (busy.current === current) busy.current = null; }
  };
  const confirm = async () => {
    if (selection.kind !== 'review' || busy.current !== null) return;
    const reviewed = selection;
    const current = ++revision.current;
    busy.current = current;
    setSelection({...reviewed, kind: 'sending'}); setError('');
    try {
      const guard = reviewed.updatedMs === null ? 'expect_absent=true' : `expected_updated_ms=${reviewed.updatedMs}`;
      await admin.change(`/v1/admin/native-profiles?${guard}`, reviewed.profile);
      if (current === revision.current) { setSelection({kind: 'notice', message: `Imported ${reviewed.profile.server}.`}); onImported(); }
    } catch {
      if (current === revision.current) { setSelection({kind: 'idle'}); setError('Import was not confirmed. Refresh the catalogue and choose the file again.'); onImported(); }
    } finally { if (busy.current === current) busy.current = null; if (current === revision.current && fileInput.current) fileInput.current.value = ''; }
  };
  const working = selection.kind === 'reading' || selection.kind === 'sending';
  return <article>
    <h3>Import broker profile</h3>
    <label>Profile exported by the desk<input ref={fileInput} type="file" accept=".json,application/json" disabled={working} onChange={event => { void choose(event.target.files?.[0]); }} /></label>
    <p>JSON, at most 64 KiB. Exported account credentials are excluded from the upload.</p>
    <ErrorNote message={error} />
    {selection.kind === 'reading' ? <p role="status">Reading and reviewing profile…</p> : null}
    {selection.kind === 'notice' ? <p role="status">{selection.message}</p> : null}
    {selection.kind === 'review' || selection.kind === 'sending' ? <section aria-label="Broker profile import review">
      <h4>{selection.profile.server}</h4>
      <p>{selection.profile.broker || 'Broker name not supplied'}</p>
      <p>{selection.updatedMs === null ? 'Adds a new server profile.' : `Replaces the profile updated ${new Date(selection.updatedMs).toLocaleString()}.`}</p>
      <button type="button" disabled={working} onClick={() => { void confirm(); }}>{working ? 'Importing…' : selection.updatedMs === null ? 'Confirm import' : 'Confirm replacement'}</button>
      <button type="button" className="crm-secondary" disabled={working} onClick={() => { ++revision.current; setSelection({kind: 'idle'}); if (fileInput.current) fileInput.current.value = ''; }}>Cancel import</button>
    </section> : null}
  </article>;
}
