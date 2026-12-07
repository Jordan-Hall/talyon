import type {Decoder} from './decode';
import {Problem} from './http';
import {BrowserNativeSession, type NativeAccount, type NativeTradeCommand, type NativeTradeResult} from './native-session';
import {nativeReadSnapshot, type NativeReadSnapshot} from './native-snapshot';
import type {NativeLiveBook} from './native-live-book';
import type {NativeQuotePrices} from './native-quote-prices';
import {nativeSocketCapability, type NativeTunnelConnector} from './native-socket';
import type {TradingMethod, TradingRuntime} from './trading-worker';
import {decodeNativeQuotes, type NativeQuoteObservations} from './native-quotes';
import type {NativePacket} from './native-socket';
import {decodeNativeHistory,nativeBarRequest,type NativeCandleHistory} from './native-history';

export type NativeReadConnection = Pick<BrowserNativeSession,'connected'|'account'|'initialSnapshot'|'liveBook'|'quotePrices'|'subscribe'|'close'|'read'> & Partial<Pick<BrowserNativeSession,'sendTrade'>>;
export type BrowserNativeReadState = Readonly<{
  engine:'mt5-native';
  account:NativeAccount;
  baseline:NativeReadSnapshot;
  liveBook:NativeLiveBook;
  prices:NativeQuotePrices;
  quotes:Readonly<{state:'not-observed'}|{state:'observed';packet:NativeQuoteObservations}>;
  authority:Readonly<{execution:'unavailable';serverIdentity:'configured-profile';bookCompleteness:'unknown';liveFreshness:'not_established'}>;
}>;

/** Owns one authenticated native read lifetime. Never supplies dispatch authority. */
export class BrowserNativeReadRuntime implements TradingRuntime {
  readonly engine = 'mt5-native';
  private readonly login:string;
  private readonly baseline:NativeReadSnapshot;
  private stopped = false;
  private closing:Promise<void>|undefined;
  private readonly observers = new Set<()=>void>();
  private readonly updates = new Set<()=>void>();
  private quotes:NativeQuoteObservations|undefined;
  private queued=0;
  private readingHistory=false;
  private tail:Promise<void>=Promise.resolve();
  private unsubscribe=()=>{};
  private monitor:ReturnType<typeof setInterval>|undefined;
  private readonly abort = () => {void this.close();};
  constructor(private readonly connection:NativeReadConnection,private readonly owner:AbortSignal) {
    if(owner.aborted || !connection.connected) {
      void connection.close().catch(()=>undefined);
      throw new Problem('The local native account is disconnected.');
    }
    try {
      this.baseline = nativeReadSnapshot(connection.initialSnapshot,'native_read_runtime');
      this.login = this.baseline.account.login;
      if(connection.account.login !== this.login) throw new Error('Account mismatch');
    } catch {
      void connection.close().catch(()=>undefined);
      throw new Problem('The native account baseline was refused. Reconnect before reading the account.');
    }
    owner.addEventListener('abort',this.abort,{once:true});
    try {
      const unsubscribe=connection.subscribe(packet=>this.observe(packet));
      if(this.stopped||owner.aborted)unsubscribe();
      else {
        this.unsubscribe=unsubscribe;
        this.monitor=setInterval(()=>{if(!connection.connected)void this.close();},1000);
      }
    }catch {
      void this.close();
      throw new Problem('The native account observation could not start. Reconnect before reading it.');
    }
    if(owner.aborted) this.abort();
  }
  private observe(packet:NativePacket):void {
    if(this.stopped||this.owner.aborted)return;
    if(packet.command!==50&&packet.command!==51){for(const update of [...this.updates])update();return;}
    if(packet.body.byteLength>65536||this.queued>=32){void this.close();return;}
    const command=packet.command;
    const bytes=packet.body.slice();
    try {this.currentAccount();}catch {void this.close();return;}
    this.queued++;
    this.tail=this.tail.then(async()=>{
      try {
        this.currentAccount();
        const decoded=await decodeNativeQuotes(bytes,command);
        this.currentAccount();
        this.quotes=decoded;
        for(const update of [...this.updates]){if(this.stopped||this.owner.aborted)break;update();}
      }catch {void this.close();}
      finally {this.queued--;}
    });
  }
  static async connect(options:{host:string;port:number;login:string;password:string;profileJson:string;otp?:string;signal:AbortSignal;timeoutMs?:number;tunnelConnect?:NativeTunnelConnector}):Promise<BrowserNativeReadRuntime> {
    const capability = nativeSocketCapability();
    if(!capability.available && !options.tunnelConnect) throw new Problem(capability.reason);
    if(options.signal.aborted) throw new DOMException('The native connection was cancelled.','AbortError');
    const {loadNativeCodec,nativeReadCodec} = await import('../wasm/engines');
    const module = await loadNativeCodec();
    const connection = await BrowserNativeSession.connect({...options,
      createCodec:(login,password,profile)=>nativeReadCodec(module,login,password,profile),
      createDecoder:()=>new module.NativeFrameDecoder()});
    return new BrowserNativeReadRuntime(connection,options.signal);
  }
  private available():void {
    if(this.stopped || this.owner.aborted || !this.connection.connected) throw new Problem('The local native account is disconnected. Reconnect before reading it.');
  }
  private currentAccount():NativeAccount {
    this.available();
    let account:NativeAccount;
    try {account=this.connection.account;} catch {
      void this.close();
      throw new Problem('The local native account is unavailable. Reconnect before reading it.');
    }
    if(account.login !== this.login || account.server !== this.baseline.account.profile_server || account.mode !== this.baseline.account.profile_mode) {
      void this.close();
      throw new Problem('The native account identity changed. Reconnect before reading it.');
    }
    return account;
  }
  readState():BrowserNativeReadState {
    const account=this.currentAccount();
    return {engine:'mt5-native',account:{...account},baseline:structuredClone(this.baseline),liveBook:this.connection.liveBook,prices:this.connection.quotePrices,quotes:this.quotes===undefined?{state:'not-observed'}:{state:'observed',packet:structuredClone(this.quotes)},
      authority:{execution:'unavailable',serverIdentity:'configured-profile',bookCompleteness:'unknown',liveFreshness:'not_established'}};
  }
  async sendTrade(command:NativeTradeCommand,bid:number,ask:number,signal?:AbortSignal):Promise<NativeTradeResult> {
    this.currentAccount();
    if(!this.connection.sendTrade) throw new Problem('This native runtime does not support client trade dispatch.');
    return this.connection.sendTrade(command,bid,ask,signal??this.owner);
  }
  async readHistory(options:{symbol:string;year:number;month:number;day:number;signal?:AbortSignal}):Promise<{accountLogin:string;profileServer:string;requestedDate:{year:number;month:number;day:number};history:NativeCandleHistory}> {
    const {symbol,year,month,day,signal}=options;
    if(signal?.aborted)throw new DOMException('The history read was cancelled.','AbortError');
    const account={...this.currentAccount()};
    if(this.readingHistory)throw new Problem('A local native history read is already in progress.');
    this.readingHistory=true;
    let dispatched=false;
    const guard=()=>{this.currentAccount();if(signal?.aborted)throw new DOMException('The history read was cancelled.','AbortError');};
    try {
      const body=await nativeBarRequest(symbol,year,month,day);
      guard();dispatched=true;
      const packet=await this.connection.read(102,body,signal??this.owner);
      guard();
      if(packet.command!==102)throw new Problem('The native history response command changed.');
      const history=await decodeNativeHistory(packet.body,symbol);
      guard();
      return {accountLogin:account.login,profileServer:account.server,requestedDate:{year,month,day},history};
    }catch(error){
      if(dispatched){void this.close();throw new Problem('The local native history read was refused. Reconnect before requesting history again.');}
      throw error;
    }finally{this.readingHistory=false;}
  }
  async request<T>(path:string,decoder:Decoder<T>,method:TradingMethod,body?:unknown,signal?:AbortSignal):Promise<T> {
    if(signal?.aborted) throw new DOMException('The local request was cancelled.','AbortError');
    if(path==='/status' && method==='GET' && body===undefined) {
      return decoder({connected:!this.stopped && !this.owner.aborted && this.connection.connected,account_id:null,
        transport:!this.stopped && !this.owner.aborted && this.connection.connected?'mt5-native':null},'$');
    }
    this.available();
    if(method!=='GET' || body!==undefined) throw new Problem('This local native runtime supports account reads only. Trading and account mutations are unavailable.');
    if(path==='/core/read-baseline') return decoder(this.readState(),'$');
    if(path==='/core/execution') return decoder({account:{paused:true,pause_reason:'Local native execution is unavailable.',hard_stop:null}},'$');
    if(path==='/core/state') throw new Problem('The native read baseline has no verified complete live account book. Core trading state is unavailable.');
    throw new Problem('This operation is unavailable in the local native read runtime.');
  }
  events(signal:AbortSignal,receive:(event:string,value:unknown)=>void):Promise<void> {
    try {this.available();} catch(error) {return Promise.reject(error);}
    if(signal.aborted) return Promise.reject(new DOMException('The local observation was cancelled.','AbortError'));
    return new Promise((resolve,reject)=>{
      let finished=false;
      let unsubscribe=()=>{};
      const finish=(error?:unknown)=>{
        if(finished)return;finished=true;clearInterval(timer);unsubscribe();signal.removeEventListener('abort',cancel);this.observers.delete(end);
        if(error===undefined)resolve();else reject(error);
      };
      const cancel=()=>finish();
      const end=()=>finish(new Problem('The local native account observation ended.'));
      const emit=()=>{
        try {receive('native-read-baseline',this.readState());}
        catch(error) {finish(error);}
      };
      const timer=setInterval(()=>{if(!this.connection.connected)end();},1000);
      this.observers.add(end);signal.addEventListener('abort',cancel,{once:true});
      try {this.updates.add(emit);unsubscribe=()=>this.updates.delete(emit);if(finished)unsubscribe();else emit();}
      catch(error) {finish(error);}
    });
  }
  close():Promise<void> {
    if(this.closing)return this.closing;
    this.stopped=true;this.owner.removeEventListener('abort',this.abort);
    clearInterval(this.monitor);
    this.unsubscribe();this.updates.clear();this.quotes=undefined;
    for(const end of [...this.observers])end();
    this.closing=this.connection.close().catch(()=>undefined);
    return this.closing;
  }
}
