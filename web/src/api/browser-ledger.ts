import { array, bool, nullable, num, object, str, type Infer } from './decode';
import { evaluateReceiptStart } from '../wasm/policy';

const receiptDecoder = object({ id:str, account:str, payload:str, status:str,
  result_json:nullable(str), error:nullable(str), cash:num, consumed:bool });
const stateDecoder = object({ revision:num, generation:num, epoch:num, writer:str,
  expires:num, receipts:array(receiptDecoder) });
type State = Infer<typeof stateDecoder>;
type Receipt = Infer<typeof receiptDecoder>;
export type AccountIdentity = Readonly<{ server:string; login:string }>;
export type WriterFence = Readonly<{ account:string; writer:string; generation:number; epoch:number }>;
export type SyntheticPermit = Readonly<{ kind:'synthetic-storage-permit'; fence:WriterFence; id:string; expires:number }>;
export type StorageStart =
  | { kind:'committed'; permit:SyntheticPermit }
  | { kind:'replay'; resultJson:string }
  | { kind:'held'; reason:string };
/** Storage admission is deliberately separate from broker/risk admission. */
export type StorageReview = Readonly<{ authenticated:true; identityVerified:true;
  bookCompleteness:'complete'; observedEpoch:number; validUntil:number;
  reservationCash:number; reservationCeiling:number }>;

export function browserAccountKey(identity:AccountIdentity):string {
  if (!identity.server.trim() || identity.server !== identity.server.trim()
      || identity.login.length > 19 || !/^[1-9][0-9]*$/.test(identity.login) || BigInt(identity.login) > 9223372036854775807n) {
    throw new Error('verified_account_identity_required');
  }
  return JSON.stringify([identity.server, identity.login]);
}
function increment(value:number):number {
  if (!Number.isSafeInteger(value) || value < 0 || value === Number.MAX_SAFE_INTEGER) throw new Error('ledger_counter_exhausted');
  return value + 1;
}
function validState(value:unknown, account:string):State {
  const state = stateDecoder(value, 'browser-ledger');
  for (const counter of [state.revision,state.generation,state.epoch]) {
    if (!Number.isSafeInteger(counter) || counter < 0) throw new Error('corrupt_ledger_counter');
  }
  const ids = new Set<string>();
  for (const receipt of state.receipts) {
    if (!receipt.id || receipt.account !== account || ids.has(receipt.id) || receipt.cash < 0) throw new Error('corrupt_ledger_receipt');
    ids.add(receipt.id);
  }
  return state;
}
function current(state:State, fence:WriterFence):boolean {
  return state.writer === fence.writer && state.generation === fence.generation
    && state.epoch === fence.epoch && state.expires > Date.now();
}
function fenceOf(account:string, state:State):WriterFence {
  return Object.freeze({account,writer:state.writer,generation:state.generation,epoch:state.epoch});
}

/** Not installed in trading UI. Never accepts a broker send callback. All
 * reservations survive receipt settlement until separate broker reconciliation. */
export class BrowserLedger {
  private constructor(private readonly db:IDBDatabase) {}
  static async open(name='gold-desk-browser-ledger-v1'):Promise<BrowserLedger> {
    const db = await new Promise<IDBDatabase>((resolve,reject) => {
      const request = indexedDB.open(name,1);
      request.onupgradeneeded = () => request.result.createObjectStore('accounts');
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error ?? new Error('ledger_open_failed'));
      request.onblocked = () => reject(new Error('ledger_open_blocked'));
    });
    db.onversionchange = () => db.close();
    return new BrowserLedger(db);
  }
  close():void { this.db.close(); }

  private transaction<T>(account:string, mode:IDBTransactionMode,
      action:(state:State|null, save:(state:State)=>void)=>T):Promise<T> {
    return new Promise<T>((resolve,reject) => {
      const tx = this.db.transaction('accounts',mode);
      const store = tx.objectStore('accounts');
      let output:{value:T}|null = null;
      let failure:unknown = null;
      tx.oncomplete = () => output === null ? reject(new Error('ledger_missing_result')) : resolve(output.value);
      tx.onabort = () => reject(failure ?? tx.error ?? new Error('ledger_transaction_aborted'));
      tx.onerror = () => { /* onabort is the final outcome */ };
      const request = store.get(account);
      request.onsuccess = () => {
        try {
          const raw:unknown = request.result;
          output = {value:action(raw === undefined ? null : validState(raw,account), state => { store.put(state,account); })};
        } catch (error) { failure=error; tx.abort(); }
      };
    });
  }

  /** Explicit writer takeover fences all old permits; unresolved work never resends. */
  async claim(identity:AccountIdentity, leaseMs:number):Promise<WriterFence> {
    if (!Number.isFinite(leaseMs) || leaseMs <= 0 || leaseMs > 30_000) throw new Error('invalid_writer_lease');
    const account = browserAccountKey(identity);
    const writer = crypto.randomUUID();
    return this.transaction(account,'readwrite',(previous,save) => {
      const state:State = previous ?? {revision:0,generation:0,epoch:0,writer:'',expires:0,receipts:[]};
      state.generation=increment(state.generation); state.epoch=increment(state.epoch);
      state.revision=increment(state.revision); state.writer=writer; state.expires=Date.now()+leaseMs;
      for (const receipt of state.receipts) if (receipt.status === 'dispatching') {
        receipt.status='uncertain'; receipt.error='writer_restarted_after_dispatch_started';
      }
      save(state); return fenceOf(account,state);
    });
  }
  async advanceEpoch(fence:WriterFence):Promise<WriterFence> {
    return this.transaction(fence.account,'readwrite',(state,save) => {
      if (!state || !current(state,fence)) throw new Error('stale_writer');
      state.epoch=increment(state.epoch); state.revision=increment(state.revision);
      save(state); return fenceOf(fence.account,state);
    });
  }
  async inspect(fence:WriterFence):Promise<Readonly<{revision:number; reservedCash:number; receipts:readonly Receipt[]}>> {
    return this.transaction(fence.account,'readonly',state => {
      if (!state) throw new Error('ledger_account_missing');
      return {revision:state.revision,reservedCash:state.receipts.reduce((sum,row)=>sum+row.cash,0),receipts:state.receipts};
    });
  }
  async prepareSynthetic(fence:WriterFence, id:string, payload:string,
      review:StorageReview):Promise<StorageStart> {
    fence=Object.freeze({...fence});
    if (!id || id.length > 128 || new TextEncoder().encode(payload).length > 1024*1024) throw new Error('invalid_mutation');
    JSON.parse(payload); // Validate syntax without replacing original Int64 JSON text.
    const frozenReview = {...review};
    const before = await this.transaction(fence.account,'readonly',state => {
      if (!state || !current(state,fence)) throw new Error('stale_writer');
      return state;
    });
    const stored = before.receipts.find(row=>row.id === id);
    const decision = await evaluateReceiptStart(JSON.stringify({account:fence.account,payload,
      stored:stored ? {account:stored.account,payload:stored.payload,status:stored.status,
        result_json:stored.result_json,error:stored.error} : null}));
    return this.transaction(fence.account,'readwrite',(state,save):StorageStart => {
      if (!state || !current(state,fence)) return {kind:'held',reason:'stale_writer'};
      if (state.revision !== before.revision) return {kind:'held',reason:'ledger_changed_review_again'};
      if (!decision.ok) return {kind:'held',reason:decision.error};
      if (decision.decision.kind === 'replay') return {kind:'replay',resultJson:decision.decision.result_json};
      if (decision.decision.kind === 'uncertain') return {kind:'held',reason:decision.decision.reason};
      const cash = frozenReview.reservationCash;
      const total = state.receipts.reduce((sum,row)=>sum+row.cash,0)+cash;
      if (frozenReview.authenticated !== true || frozenReview.identityVerified !== true
          || frozenReview.bookCompleteness !== 'complete' || frozenReview.observedEpoch !== state.epoch
          || !Number.isFinite(frozenReview.validUntil) || frozenReview.validUntil <= Date.now()
          || !Number.isFinite(cash) || cash < 0 || !Number.isFinite(total)
          || !Number.isFinite(frozenReview.reservationCeiling) || frozenReview.reservationCeiling < total) {
        return {kind:'held',reason:'storage_review_invalid'};
      }
      state.receipts.push({id,account:fence.account,payload,status:'dispatching',result_json:null,error:null,cash,consumed:false});
      state.revision=increment(state.revision); save(state);
      return {kind:'committed',permit:Object.freeze({kind:'synthetic-storage-permit',fence:Object.freeze({...fence}),id,expires:Math.min(state.expires,frozenReview.validUntil)})};
    });
  }
  /** One-shot synthetic proof only. This is NOT broker execution admission. */
  async consumeSynthetic(permit:SyntheticPermit):Promise<boolean> {
    permit=Object.freeze({...permit,fence:Object.freeze({...permit.fence})});
    return this.transaction(permit.fence.account,'readwrite',(state,save) => {
      if (!state || !current(state,permit.fence) || !Number.isFinite(permit.expires) || permit.expires <= Date.now()) return false;
      const receipt=state.receipts.find(row=>row.id === permit.id);
      if (!receipt || receipt.status !== 'dispatching' || receipt.consumed) return false;
      receipt.consumed=true; state.revision=increment(state.revision); save(state); return true;
    });
  }
  async recordSyntheticOutcome(permit:SyntheticPermit, outcome:
      {kind:'uncertain';reason:string}|{kind:'settled';resultJson:string}):Promise<void> {
    permit=Object.freeze({...permit,fence:Object.freeze({...permit.fence})});
    outcome={...outcome};
    const result = outcome.kind === 'settled' ? object({ok:bool})(JSON.parse(outcome.resultJson),'receipt-result') : null;
    await this.transaction(permit.fence.account,'readwrite',(state,save) => {
      if (!state || !current(state,permit.fence)) throw new Error('stale_writer');
      const receipt=state.receipts.find(row=>row.id === permit.id);
      if (!receipt || receipt.status !== 'dispatching' || !receipt.consumed) throw new Error('synthetic_dispatch_required');
      if (outcome.kind === 'uncertain') { receipt.status='uncertain'; receipt.error=outcome.reason; }
      else { receipt.status=result?.ok ? 'succeeded' : 'rejected'; receipt.result_json=outcome.resultJson; }
      state.revision=increment(state.revision); save(state);
    });
  }
}
