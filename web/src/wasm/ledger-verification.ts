import { BrowserLedger, browserAccountKey, type StorageReview, type WriterFence } from '../api/browser-ledger';

/** Real IndexedDB + real Rust WASM. Only a unique, newly created test DB is used. */
export async function verifyBrowserLedger():Promise<{checks:string[]}> {
  const name=`gold-desk-ledger-verification-${crypto.randomUUID()}`;
  const checks:string[]=[];
  const assert=(condition:boolean,label:string) => { if (!condition) throw new Error(label); checks.push(label); };
  let ledger:BrowserLedger|null=null;
  let second:BrowserLedger|null=null;
  const identity={server:'Synthetic verified broker',login:'9223372036854775807'};
  const payload='{"type":"cancel_order","ticket":9223372036854775807}';
  const review=(fence:WriterFence,cash=10):StorageReview => ({authenticated:true,identityVerified:true,
    bookCompleteness:'complete',observedEpoch:fence.epoch,validUntil:Date.now()+20_000,
    reservationCash:cash,reservationCeiling:25});
  try {
    ledger=await BrowserLedger.open(name);
    second=await BrowserLedger.open(name);
    const fence=await ledger.claim(identity,30_000);
    assert(browserAccountKey(identity) === browserAccountKey({...identity}), 'same verified account has one engine-independent key');
    const starts=await Promise.all([ledger.prepareSynthetic(fence,'parallel',payload,review(fence)),
      second.prepareSynthetic(fence,'parallel',payload,review(fence))]);
    const committed=starts.find(result=>result.kind === 'committed');
    if (!committed || committed.kind !== 'committed') throw new Error('missing committed receipt');
    assert(starts.filter(result=>result.kind === 'committed').length === 1,'concurrent starts commit once');
    const inspection=await second.inspect(fence);
    assert(inspection.receipts.length === 1 && inspection.reservedCash === 10,'receipt and reservation durable before permit');
    assert(await ledger.consumeSynthetic(committed.permit),'first synthetic consume succeeds');
    assert(!await second.consumeSynthetic(committed.permit),'synthetic permit cannot be consumed twice');
    await ledger.recordSyntheticOutcome(committed.permit,{kind:'settled',resultJson:'{"ok":true,"order":9223372036854775807}'});
    const replay=await second.prepareSynthetic(fence,'parallel',payload,review(fence));
    assert(replay.kind === 'replay' && replay.resultJson.includes('9223372036854775807'),'settled replay preserves exact Int64 result');
    const conflict=await second.prepareSynthetic(fence,'parallel',payload.replace('5807','5806'),review(fence));
    assert(conflict.kind === 'held','payload collision cannot dispatch');
    assert((await ledger.inspect(fence)).reservedCash === 10,'settled receipt does not release risk');
    const pending=await ledger.prepareSynthetic(fence,'restart',payload,review(fence));
    if (pending.kind !== 'committed') throw new Error('restart setup refused');
    const restarted=await second.claim(identity,30_000);
    assert(!await ledger.consumeSynthetic(pending.permit),'takeover fences previous committed permit');
    const uncertain=await second.prepareSynthetic(restarted,'restart',payload,review(restarted));
    assert(uncertain.kind === 'held' && uncertain.reason === 'writer_restarted_after_dispatch_started','restart holds dispatching receipt');
    assert((await second.inspect(restarted)).reservedCash === 20,'restart retains reservation');
    const exceeded=await second.prepareSynthetic(restarted,'over-budget',payload,review(restarted));
    assert(exceeded.kind === 'held' && (await second.inspect(restarted)).receipts.length === 2,'budget refusal writes neither receipt nor reservation');
    const nextEpoch=await second.advanceEpoch(restarted);
    const stale=await second.prepareSynthetic(nextEpoch,'stale-book',payload,review(restarted,0));
    assert(stale.kind === 'held','old observation epoch cannot commit');
    const expired=await second.prepareSynthetic(nextEpoch,'expired-book',payload,{...review(nextEpoch,0),validUntil:0});
    assert(expired.kind === 'held','expired observation cannot commit');
    const other=await second.claim({...identity,server:'Another synthetic broker'},30_000);
    assert((await second.inspect(other)).reservedCash === 0,'verified server separates account reservations');
    const short=await second.prepareSynthetic(other,'short-review',payload,{...review(other,0),validUntil:Date.now()+100});
    if (short.kind !== 'committed') throw new Error('expiry setup refused');
    await new Promise<void>(resolve=>setTimeout(resolve,120));
    assert(!await second.consumeSynthetic(short.permit),'observation expiry fences committed synthetic permit');
    const corrupt=await second.prepareSynthetic(other,'corrupt-result',payload,review(other,1));
    if (corrupt.kind !== 'committed') throw new Error('corrupt receipt setup refused');
    assert(await second.consumeSynthetic(corrupt.permit),'corrupt receipt synthetic setup consumed');
    const outcome={kind:'settled',resultJson:'{"ok":true,"order":9223372036854775808}'} satisfies {kind:'settled';resultJson:string};
    const writing=second.recordSyntheticOutcome(corrupt.permit,outcome);
    outcome.resultJson='{"ok":true,"order":1}';
    await writing;
    const corruptedReplay=await second.prepareSynthetic(other,'corrupt-result',payload,review(other,0));
    assert(corruptedReplay.kind === 'replay' && corruptedReplay.resultJson.includes('broker_mutation_result_missing'),
      'corrupt settled result replays refusal and captured outcome cannot change');
    assert((await second.inspect(other)).reservedCash === 1,'corrupt settled receipt retains risk');
    // Deliberate corrupt counter in THIS uniquely created synthetic database.
    const injected=await new Promise<IDBDatabase>((resolve,reject)=>{
      const request=indexedDB.open(name,1); request.onsuccess=()=>resolve(request.result); request.onerror=()=>reject(request.error);
    });
    try {
      await new Promise<void>((resolve,reject)=>{
        const tx=injected.transaction('accounts','readwrite');
        tx.objectStore('accounts').put({revision:0,generation:Number.MAX_SAFE_INTEGER,epoch:0,
          writer:'unchanged',expires:0,receipts:[]},other.account);
        tx.oncomplete=()=>resolve(); tx.onabort=()=>reject(tx.error);
      });
      let aborted=false;
      try { await second.claim({...identity,server:'Another synthetic broker'},30_000); } catch { aborted=true; }
      assert(aborted,'counter exhaustion aborts entire transaction');
      const raw:unknown=await new Promise((resolve,reject)=>{
        const tx=injected.transaction('accounts','readonly'); const request=tx.objectStore('accounts').get(other.account);
        request.onsuccess=()=>resolve(request.result); request.onerror=()=>reject(request.error);
      });
      assert(typeof raw === 'object' && raw !== null && 'writer' in raw && raw.writer === 'unchanged',
        'aborted takeover cannot overwrite writer');
    } finally { injected.close(); }
    return {checks};
  } finally {
    ledger?.close(); second?.close();
    await new Promise<void>((resolve,reject) => {
      const request=indexedDB.deleteDatabase(name);
      request.onsuccess=()=>resolve(); request.onerror=()=>reject(request.error);
      request.onblocked=()=>reject(new Error('synthetic_database_cleanup_blocked'));
    });
  }
}
