import type {Decoder} from './decode';
import {loadBrokerOrigins,permittedBrokerEndpoint} from './broker-origins';
import {Problem} from './http';
import {decodeWebTerminalAccount,type WebTerminalAccountRead} from './webterminal-account';
import {decodeWebTerminalLoginBook,type WebTerminalLoginBook} from './webterminal-login-book';
import {WebTerminalLiveBook,type WebTerminalLiveBookState} from './webterminal-live-book';
import {decodeWebTerminalCatalog,type WebTerminalCatalog} from './webterminal-catalog';
import {WebTerminalQuoteDecoder,type WebTerminalQuotePacket} from './webterminal-quotes';
import {WebTerminalSpecRead,type WebTerminalSpecs} from './webterminal-specs';
import {BrowserWebTerminalSession,type ReadFrame} from './webterminal-session';
import type {TradingMethod,TradingRuntime} from './trading-worker';
import {decodeWebTerminalHistory,webTerminalCandleRequest,type WebTerminalTimeframe,type WebTerminalCandleHistory} from './webterminal-history';

export type WebTerminalReadConnection = Pick<BrowserWebTerminalSession,'connected'|'read'|'subscribe'|'close'> & Partial<Pick<BrowserWebTerminalSession,'sendTrade'>>;
export type BrowserWebTerminalReadState = Readonly<{engine:'mt5-webterminal';account:WebTerminalAccountRead;
  loginBook:{state:'not-read'}|{state:'provided';snapshot:WebTerminalLoginBook};
  liveBook:WebTerminalLiveBookState;
  catalog:{state:'not-read'}|{state:'provided';value:WebTerminalCatalog};
  quotes:{state:'not-observed'}|{state:'observed';packet:WebTerminalQuotePacket};
  authority:Readonly<{execution:'unavailable';serverIdentity:'reported-unverified';bookCompleteness:'unknown';liveFreshness:'not_established'}>}>;
const cancelled=()=>new DOMException('The local WebTerminal operation was cancelled.','AbortError');

/** Owns account-read packets, never broker trade authority or a Hub trading fallback. */
export class BrowserWebTerminalReadRuntime implements TradingRuntime {
  readonly engine='mt5-webterminal';
  private stopped=false;
  private refreshing=false;
  private readingBook=false;
  private readingHistory=false;
  private readingSpecs=false;
  private specReader:WebTerminalSpecRead|undefined;
  private catalogBytes:Uint8Array|undefined;
  private loginBook:WebTerminalLoginBook|undefined;
  private readingCatalog=false;
  private catalog:WebTerminalCatalog|undefined;
  private quoteDecoder:WebTerminalQuoteDecoder|undefined;
  private quotes:WebTerminalQuotePacket|undefined;
  private unsubscribe:()=>void=()=>{};
  private monitor:ReturnType<typeof setInterval>|undefined;
  private readonly observers=new Set<{emit():void;end():void}>();
  private readonly abort=()=>this.close();
  private constructor(private readonly connection:WebTerminalReadConnection,private account:WebTerminalAccountRead,
      private readonly owner:AbortSignal,private readonly liveBook:WebTerminalLiveBook) {
    owner.addEventListener('abort',this.abort,{once:true});
    if(owner.aborted){this.close();return;}
    try {
      const unsubscribe=connection.subscribe(frame=>this.readPacket(frame));
      if(this.stopped){unsubscribe();return;}
      this.unsubscribe=unsubscribe;
      this.monitor=setInterval(()=>{if(!connection.connected)this.close();},1000);
    } catch(error) {this.close();throw error;}
  }
  static async connect(options:{endpoint:string;login:string;password:string;server:string;signal:AbortSignal;timeoutMs?:number}):Promise<BrowserWebTerminalReadRuntime> {
    if(options.signal.aborted)throw cancelled();
    // Site policy contains no broker credentials. An unconfigured endpoint stops here.
    const endpoint=permittedBrokerEndpoint(options.endpoint,await loadBrokerOrigins(options.signal));
    if(options.signal.aborted)throw cancelled();
    const {loadWebTerminalCodec}=await import('../wasm/engines');
    const module=await loadWebTerminalCodec();
    if(options.signal.aborted)throw cancelled();
    let connection:BrowserWebTerminalSession;
    try {connection=await BrowserWebTerminalSession.connect({...options,endpoint,createCodec:()=>new module.WebTermSession()});}
    catch {if(options.signal.aborted)throw cancelled();throw new Problem('The local WebTerminal connection failed. Check the broker endpoint, certificate, Origin permission and account credentials.');}
    return BrowserWebTerminalReadRuntime.fromSession(connection,options.login,options.server,options.signal);
  }
  static async fromSession(connection:WebTerminalReadConnection,login:string,server:string,owner:AbortSignal):Promise<BrowserWebTerminalReadRuntime> {
    let book:WebTerminalLiveBook|undefined;
    let closed=false;
    const close=()=>{if(closed)return;closed=true;connection.close();};
    const owned:WebTerminalReadConnection={get connected(){return connection.connected;},read:connection.read.bind(connection),subscribe:connection.subscribe.bind(connection),close,...(connection.sendTrade?{sendTrade:connection.sendTrade.bind(connection)}:{})};
    try {
      if(owner.aborted || !connection.connected)throw cancelled();
      const reply=await connection.read(3,new Uint8Array(),owner);
      if(reply.command!==3 || reply.code!==0)throw new Error('Account read refused');
      const account=await decodeWebTerminalAccount(reply.body.slice(),login,server);
      if(owner.aborted || !connection.connected)throw cancelled();
      book=await WebTerminalLiveBook.create();
      if(owner.aborted || !connection.connected)throw cancelled();
      const runtime=new BrowserWebTerminalReadRuntime(owned,account,owner,book);
      runtime.available();return runtime;
    } catch {
      book?.close();
      try {close();} catch { /* Close failures never expose credentials. */ }
      if(owner.aborted)throw cancelled();
      throw new Problem('The local WebTerminal account read was refused. Reconnect before reading the account.');
    }
  }
  private available():void {
    if(this.stopped || this.owner.aborted || !this.connection.connected)throw new Problem('The local WebTerminal account is disconnected. Reconnect before reading it.');
  }
  readState():BrowserWebTerminalReadState {
    this.available();
    return {engine:'mt5-webterminal',account:{...this.account},loginBook:this.loginBook===undefined?{state:'not-read'}:{state:'provided',snapshot:structuredClone(this.loginBook)},
      liveBook:this.liveBook.read(),
      catalog:this.catalog===undefined?{state:'not-read'}:{state:'provided',value:structuredClone(this.catalog)},
      quotes:this.quotes===undefined?{state:'not-observed'}:{state:'observed',packet:structuredClone(this.quotes)},
      authority:{execution:'unavailable',serverIdentity:'reported-unverified',bookCompleteness:'unknown',liveFreshness:'not_established'}};
  }
  /** Sends one client-signed encrypted MT5 WebTerminal trade operation directly over WSS. */
  async sendTrade(options:{symbol:string;tradeAction:number;volume:number;digits:number;tradeType:number;price:number;sl?:number;tp?:number;orderTicket?:number;positionTicket?:number;comment?:string;signal?:AbortSignal}):Promise<{code:number;command:number}> {
    this.available();
    if(options.signal?.aborted) throw cancelled();
    if(!this.connection.sendTrade) throw new Problem('This WebTerminal session does not support client trade dispatch.');
    const {loadWebTerminalCodec} = await import('../wasm/engines');
    const mod = await loadWebTerminalCodec();
    const actionId = Math.floor(Math.random() * 0x7fffffff) + 1;
    const op = mod.webterm_trade_op(
      options.symbol,
      actionId,
      options.tradeAction,
      options.volume,
      options.digits,
      options.tradeType,
      options.price,
      options.sl ?? 0,
      options.tp ?? 0,
      options.orderTicket ?? 0,
      0,
      options.comment ?? '',
      options.positionTicket ?? 0,
      0,
      20,
    );
    const reply = await this.connection.sendTrade(op, options.signal ?? this.owner);
    return { code: reply.code, command: reply.command };
  }
  /** Reads one caller-supplied broker server interval without live candle authority. */
  async readHistory(options:{symbol:string;timeframe:WebTerminalTimeframe;fromServerSeconds:number;toServerSeconds:number;signal?:AbortSignal}):Promise<{login:string;configured_server:string;observed_server:string;interval:{fromServerSeconds:number;toServerSeconds:number};history:WebTerminalCandleHistory}> {
    const {symbol,timeframe,fromServerSeconds,toServerSeconds,signal}=options;
    this.available();if(signal?.aborted)throw cancelled();
    const {login,configured_server,observed_server}=this.account;
    if(this.readingHistory)throw new Problem('A local WebTerminal history read is already in progress.');
    this.readingHistory=true;let dispatched=false;
    const guard=()=>{this.available();if(signal?.aborted)throw cancelled();if(this.account.login!==login||this.account.configured_server!==configured_server||this.account.observed_server!==observed_server)throw new Error('Account lifetime changed');};
    try {
      const body=await webTerminalCandleRequest(symbol,timeframe,fromServerSeconds,toServerSeconds);
      guard();dispatched=true;
      const reply=await this.connection.read(11,Uint8Array.from(body),signal??this.owner);
      guard();if(reply.command!==11||reply.code!==0)throw new Error('History refused');
      const history=await decodeWebTerminalHistory(reply.body,symbol,timeframe);
      guard();return {login,configured_server,observed_server,interval:{fromServerSeconds,toServerSeconds},history};
    }catch(error){
      if(dispatched){this.close();if(signal?.aborted||this.owner.aborted)throw cancelled();throw new Problem('The local WebTerminal history read was refused. Reconnect before requesting history again.');}
      throw error;
    }finally{this.readingHistory=false;}
  }
  /** Catalog precision supplies labels, never tick-value, lot limits or trade authority. */
  async readSymbolCatalog(signal?:AbortSignal):Promise<WebTerminalCatalog> {
    this.available();if(signal?.aborted)throw cancelled();
    const {login,configured_server,observed_server}=this.account;
    if(this.catalog!==undefined)return structuredClone(this.catalog);
    if(this.readingCatalog)throw new Problem('The local WebTerminal symbol catalog is already loading.');
    this.readingCatalog=true;
    let candidate:WebTerminalQuoteDecoder|undefined;
    try {
      const reply=await this.connection.read(34,new Uint8Array(),signal);
      if(reply.command!==34||reply.code!==0)throw new Error('Catalog refused');
      const bytes=reply.body.slice();
      const catalog=await decodeWebTerminalCatalog(bytes);
      candidate=await WebTerminalQuoteDecoder.create(bytes);
      this.available();if(signal?.aborted)throw cancelled();
      if(this.account.login!==login||this.account.configured_server!==configured_server||this.account.observed_server!==observed_server)throw new Error('Account lifetime changed');
      this.catalog=catalog;
      this.catalogBytes=bytes;
      this.quoteDecoder=candidate;candidate=undefined;
      for(const observer of [...this.observers])observer.emit();
      this.available();if(signal?.aborted)throw cancelled();
      return structuredClone(catalog);
    } catch {
      candidate?.close();
      this.close();if(signal?.aborted||this.owner.aborted)throw cancelled();
      throw new Problem('The local WebTerminal symbol catalog was refused. Reconnect before reading it.');
    } finally {this.readingCatalog=false;}
  }
  async readSymbolSpecs(names:readonly string[],signal?:AbortSignal):Promise<{login:string;configured_server:string;observed_server:string;specs:WebTerminalSpecs}> {
    this.available();if(signal?.aborted)throw cancelled();
    if(this.catalogBytes===undefined)throw new Problem('Read the local symbol catalog before selecting full specifications.');
    if(this.readingSpecs)throw new Problem('A local symbol specification read is already in progress.');
    const selected=[...names];const bytes=this.catalogBytes;
    const {login,configured_server,observed_server}=this.account;
    this.readingSpecs=true;let reader:WebTerminalSpecRead|undefined;let dispatched=false;
    const guard=()=>{this.available();if(signal?.aborted)throw cancelled();if(this.account.login!==login||this.account.configured_server!==configured_server||this.account.observed_server!==observed_server)throw new Error('Account lifetime changed');};
    try {
      reader=await WebTerminalSpecRead.create(bytes,selected);guard();this.specReader=reader;
      const request=reader.request();dispatched=true;
      const reply=await this.connection.read(18,Uint8Array.from(request),signal??this.owner);
      guard();if(reply.command!==18||reply.code!==0)throw new Error('Specification read refused');
      const specs=reader.decode(reply.body);guard();return {login,configured_server,observed_server,specs};
    }catch(error){
      if(dispatched){this.close();if(signal?.aborted||this.owner.aborted)throw cancelled();throw new Problem('The local symbol specification read was refused. Reconnect before requesting it again.');}
      throw error;
    }finally{reader?.close();if(this.specReader===reader)this.specReader=undefined;this.readingSpecs=false;}
  }
  private readPacket(frame:ReadFrame):void {
    if(frame.command===10){
      if(this.stopped||this.owner.aborted)return;
      try {
        this.available();if(frame.code!==0)throw new Error('Book push refused');
        this.liveBook.push(frame.body);
        for(const observer of [...this.observers])observer.emit();
      }catch{this.close();}
      return;
    }
    if(this.stopped||this.owner.aborted||!this.quoteDecoder||(frame.command!==8&&frame.command!==17))return;
    try {
      this.available();if(frame.code!==0)throw new Error('Quote push refused');
      this.quotes=this.quoteDecoder.decode(frame.body,frame.command);
      for(const observer of [...this.observers])observer.emit();
    } catch {this.close();}
  }
  /** Read command 4 once: repeated reads return the same historical login snapshot. */
  async readLoginBook(signal?:AbortSignal):Promise<{login:string;configured_server:string;observed_server:string;snapshot:WebTerminalLoginBook}> {
    this.available();if(signal?.aborted)throw cancelled();
    const {login,configured_server,observed_server}=this.account;
    if(this.loginBook!==undefined)return {login,configured_server,observed_server,snapshot:structuredClone(this.loginBook)};
    if(this.readingBook)throw new Problem('The local WebTerminal login snapshot is already loading.');
    this.readingBook=true;
    try {
      const reply=await this.connection.read(4,new Uint8Array(),signal);
      if(reply.command!==4 || reply.code!==0)throw new Error('Login snapshot refused');
      const bytes=reply.body.slice();
      const snapshot=await decodeWebTerminalLoginBook(bytes);
      this.available();if(signal?.aborted)throw cancelled();
      if(this.account.login!==login || this.account.configured_server!==configured_server || this.account.observed_server!==observed_server)throw new Error('Account lifetime changed');
      this.liveBook.seed(bytes);
      this.loginBook=snapshot;
      for(const observer of [...this.observers])observer.emit();
      this.available();if(signal?.aborted)throw cancelled();
      return {login,configured_server,observed_server,snapshot:structuredClone(snapshot)};
    } catch {
      this.close();if(signal?.aborted || this.owner.aborted)throw cancelled();
      throw new Problem('The local WebTerminal login snapshot was refused. Reconnect before reading it.');
    } finally {this.readingBook=false;}
  }
  async refreshAccount(signal?:AbortSignal):Promise<BrowserWebTerminalReadState> {
    this.available();if(signal?.aborted)throw cancelled();
    if(this.refreshing)throw new Problem('A local WebTerminal account refresh is already in progress.');
    this.refreshing=true;
    try {
      const reply=await this.connection.read(3,new Uint8Array(),signal);
      if(reply.command!==3 || reply.code!==0)throw new Error('Account read refused');
      const account=await decodeWebTerminalAccount(reply.body.slice(),this.account.login,this.account.configured_server);
      this.available();if(signal?.aborted)throw cancelled();
      // A changed reported server cannot silently replace this account lifetime.
      if(account.observed_server!==this.account.observed_server)throw new Error('Reported server changed');
      this.account=account;
      for(const observer of [...this.observers])observer.emit();
      return this.readState();
    } catch {
      this.close();if(signal?.aborted || this.owner.aborted)throw cancelled();
      throw new Problem('The local WebTerminal account refresh failed. Reconnect before reading it.');
    } finally {this.refreshing=false;}
  }
  async request<T>(path:string,decoder:Decoder<T>,method:TradingMethod,body?:unknown,signal?:AbortSignal):Promise<T> {
    if(signal?.aborted)throw cancelled();
    if(path==='/status' && method==='GET' && body===undefined) {
      const connected=!this.stopped && !this.owner.aborted && this.connection.connected;
      return decoder({connected,account_id:null,transport:connected?'mt5-webterminal':null},'$');
    }
    this.available();
    if(method!=='GET' || body!==undefined)throw new Problem('This local WebTerminal runtime supports account reads only. Trading and account mutations are unavailable.');
    if(path==='/core/read-baseline')return decoder(this.readState(),'$');
    if(path==='/core/read-login-book')return decoder(await this.readLoginBook(signal),'$');
    if(path==='/core/read-symbol-catalog')return decoder(await this.readSymbolCatalog(signal),'$');
    if(path==='/core/execution')return decoder({account:{paused:true,pause_reason:'Local WebTerminal execution is unavailable.',hard_stop:null}},'$');
    if(path==='/core/state')throw new Problem('The WebTerminal account read has no verified complete live account book. Core trading state is unavailable.');
    throw new Problem('This operation is unavailable in the local WebTerminal read runtime.');
  }
  events(signal:AbortSignal,receive:(event:string,value:unknown)=>void):Promise<void> {
    try {this.available();} catch(error) {return Promise.reject(error);}
    if(signal.aborted)return Promise.reject(cancelled());
    return new Promise((resolve,reject)=>{
      let finished=false;
      const finish=(error?:unknown)=>{
        if(finished)return;finished=true;signal.removeEventListener('abort',cancel);this.observers.delete(observer);
        if(error===undefined)resolve();else reject(error);
      };
      const cancel=()=>finish();
      const observer={emit:()=>{try {receive('webterminal-read-baseline',this.readState());} catch(error) {finish(error);}},
        end:()=>finish(new Problem('The local WebTerminal account observation ended.'))};
      this.observers.add(observer);signal.addEventListener('abort',cancel,{once:true});observer.emit();
    });
  }
  close():void {
    if(this.stopped)return;this.stopped=true;this.owner.removeEventListener('abort',this.abort);
    clearInterval(this.monitor);
    try {this.unsubscribe();} catch { /* Remaining owned resources still close. */ }
    this.quoteDecoder?.close();this.quoteDecoder=undefined;this.quotes=undefined;
    this.specReader?.close();this.specReader=undefined;this.catalogBytes=undefined;
    this.liveBook.close();
    for(const observer of [...this.observers])observer.end();
    try {this.connection.close();} catch { /* Every observer has already been fenced. */ }
  }
}

