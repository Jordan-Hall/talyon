import { useEffect, useRef, useState, type FormEvent } from 'react';
import { LocalAccountProvider, type LocalAccountState, type LocalHistoryResult } from '../api/local-account-provider';
import type { NativeTunnelConnector } from '../api/native-socket';
import type {WebTerminalTimeframe} from '../api/webterminal-history';
import {LocalCandleChart} from './LocalCandleChart';
import type {Account} from '../api/types';
import {HubError} from '../api/http';
import {BROKER_SERVERS, accountName, nativeConnections, switchWords, type NativeProfileBundle} from '../trading/mt5-accounts';
import {DEFAULT_MARKET} from '../trading/markets';
const WEB_TIMEFRAMES = ['M1','M5','M15','M30','H1','H4','D1'] satisfies readonly WebTerminalTimeframe[];
/** The words every view of this panel shows about the password. */
export const PASSWORD_PROMISE = 'Your MT5 password stays in this browser and is never sent to our servers.';
/**
 * What a signed-in member's brand account knows about their MT5 accounts:
 * the account number and server of each, and the broker's connection details
 * for one. None of these calls carries an MT5 password.
 */
export interface Mt5Directory {
    accounts(): Promise<Account[]>;
    addAccount(account: {login: number; server: string; mode: 'real' | 'demo'}): Promise<Account>;
    nativeProfile(id: number): Promise<NativeProfileBundle>;
    searchMt5Servers?(query: string): Promise<{ name: string; company: string; addresses: string[] }[]>;
}
/**
 * Logging in to MT5 from this browser. With a directory (a signed-in member)
 * each registered account offers Log in and asks only for the MT5 password;
 * the rest comes from the hub. The password stays in this form and the
 * browser's own connection to the broker, never in Hub.
 */
export function LocalAccountPanel({ provider, sessionSignal, tunnelConnect, directory, brandName = 'us' }: {
    readonly provider: LocalAccountProvider;
    readonly sessionSignal: AbortSignal;
    readonly tunnelConnect?: NativeTunnelConnector;
    readonly directory?: Mt5Directory;
    readonly brandName?: string;
}) {
    const [state, setState] = useState<LocalAccountState>(provider.state);
    const [accounts, setAccounts] = useState<Account[] | null>(null);
    const [accountsError, setAccountsError] = useState('');
    /** The account whose password is being asked for: to log in, or to switch to. */
    const [chosen, setChosen] = useState<number | null>(null);
    const [addLogin, setAddLogin] = useState('');
    const [addServer, setAddServer] = useState('');
    const [addOther, setAddOther] = useState('');
    const [serverResults, setServerResults] = useState<{ name: string; company: string; addresses: string[] }[]>([]);
    const [searchingServers, setSearchingServers] = useState(false);
    const [addMode, setAddMode] = useState<'demo' | 'real'>('demo');
    const [adding, setAdding] = useState(false);
    const [addNote, setAddNote] = useState('');
    const [engine, setEngine] = useState<'' | 'mt5-native' | 'mt5-webterminal'>('');
    const [login, setLogin] = useState('');
    const [password, setPassword] = useState('');
    const [server, setServer] = useState('');
    const [endpoint, setEndpoint] = useState('');
    const [host, setHost] = useState('');
    const [port, setPort] = useState('443');
    const [profile, setProfile] = useState('');
    const [otp, setOtp] = useState('');
    const [message, setMessage] = useState('');
    const [symbol, setSymbol] = useState('');
    const [timeframe, setTimeframe] = useState<WebTerminalTimeframe>('M1');
    const [date, setDate] = useState('');
    const [from, setFrom] = useState('');
    const [to, setTo] = useState('');
    const [history, setHistory] = useState<LocalHistoryResult | null>(null);
    const [reading, setReading] = useState(false);
    // Client-side WASM Order Ticket state
    const [tradeSymbol, setTradeSymbol] = useState(DEFAULT_MARKET);
    const [tradeLots, setTradeLots] = useState('0.01');
    const [tradeSl, setTradeSl] = useState('');
    const [tradeTp, setTradeTp] = useState('');
    const [tradeComment, setTradeComment] = useState('');
    const [tradingBusy, setTradingBusy] = useState(false);
    const [tradeNotice, setTradeNotice] = useState('');
    const revision = useRef(0), alive = useRef(false), sending = useRef(false), readingNow = useRef(false);
    const displayed = revision.current;
    const current = () => alive.current && !sessionSignal.aborted && document.visibilityState === 'visible' && revision.current === displayed;
    useEffect(() => {
        alive.current = true;
        const unsubscribe = provider.subscribe(value => {
            if (alive.current && !sessionSignal.aborted) {
                setState(value);
                if (value.kind !== 'connected')
                    setHistory(null);
            }
        });
        const clear = () => { ++revision.current; sending.current = false; readingNow.current = false; setState({ kind: 'disconnected' }); setPassword(''); setOtp(''); setProfile(''); setLogin(''); setServer(''); setEndpoint(''); setHost(''); setSymbol(''); setTimeframe('M1'); setDate(''); setFrom(''); setTo(''); setHistory(null); setReading(false); setChosen(null); void provider.disconnect(); };
        const hidden = () => {
            if (document.visibilityState !== 'visible')
                clear();
        };
        document.addEventListener('visibilitychange', hidden);
        sessionSignal.addEventListener('abort', clear, { once: true });
        if (sessionSignal.aborted || document.visibilityState !== 'visible')
            clear();
        return () => { alive.current = false; clear(); unsubscribe(); document.removeEventListener('visibilitychange', hidden); sessionSignal.removeEventListener('abort', clear); };
    }, [provider, sessionSignal]);
    useEffect(() => {
        if (!directory) return;
        let live = true;
        directory.accounts().then(list => { if (live) setAccounts(list); }, () => { if (live) setAccountsError('Your MT5 accounts did not load. Reload the page to try again.'); });
        return () => { live = false; };
    }, [directory]);
    useEffect(() => {
        if (addServer !== 'other' || !directory?.searchMt5Servers) {
            setServerResults([]);
            setSearchingServers(false);
            return;
        }
        const q = addOther.trim();
        if (q.length < 2) {
            setServerResults([]);
            setSearchingServers(false);
            return;
        }
        let alive = true;
        setSearchingServers(true);
        const timer = window.setTimeout(() => {
            void directory.searchMt5Servers?.(q).then(
                rows => { if (alive) { setServerResults(rows); setSearchingServers(false); } },
                () => { if (alive) { setServerResults([]); setSearchingServers(false); } },
            );
        }, 260);
        return () => { alive = false; window.clearTimeout(timer); };
    }, [addServer, addOther, directory]);
    /** Log in to a registered account: the hub says where the broker is, the member types only the password. */
    const logIn = async (event: FormEvent, account: Account) => {
        event.preventDefault();
        if (!current() || sending.current || !directory || !password)
            return;
        sending.current = true;
        setMessage('');
        setHistory(null);
        const secret = password, oneTime = otp;
        setPassword('');
        setOtp('');
        try {
            const endpoints = nativeConnections(await directory.nativeProfile(account.id));
            if (!current())
                return;
            let lastError: unknown = null;
            for (const connection of endpoints) {
                if (!current())
                    return;
                try {
                    await provider.connect({ engine: 'mt5-native', options: { host: connection.host, port: connection.port, login: String(account.login), password: secret, profileJson: connection.profileJson, ...(oneTime ? { otp: oneTime } : {}), ...(tunnelConnect ? { tunnelConnect } : {}) } }, sessionSignal);
                    lastError = null;
                    break;
                }
                catch (err) {
                    lastError = err;
                    // Stop retrying other access points on explicit auth/password rejection or abort.
                    const msg = err instanceof Error ? err.message.toLowerCase() : '';
                    if (sessionSignal.aborted || msg.includes('password') || msg.includes('invalid account') || msg.includes('otp') || msg.includes('authori')) {
                        throw err;
                    }
                }
            }
            if (lastError)
                throw lastError;
            if (current())
                setChosen(null);
        }
        catch (error) {
            if (current())
                setMessage(error instanceof HubError && error.status === 404
                    ? `${account.server} is not set up for logging in on the web yet. Use the app, or ask ${brandName} to add it.`
                    : error instanceof HubError && error.message
                        ? `Could not reach ${account.server}: ${error.message}`
                        : 'Could not log in. Check the MT5 password and try again.');
        }
        finally {
            if (current())
                sending.current = false;
        }
    };
    /** Register an account with the brand: its number, server and type. Never a password. */
    const addAccount = async (event: FormEvent) => {
        event.preventDefault();
        const login = Number(addLogin.trim());
        const server = (addServer === 'other' ? addOther : addServer).trim();
        if (!directory || adding)
            return;
        if (!Number.isSafeInteger(login) || login <= 0) { setAddNote('Enter your MT5 account number: digits only.'); return; }
        if (!server) { setAddNote('Choose your server.'); return; }
        setAdding(true);
        setAddNote('');
        try {
            const made = await directory.addAccount({ login, server, mode: addMode });
            if (!alive.current)
                return;
            setAccounts(list => [...(list ?? []).filter(a => a.id !== made.id), made]);
            setAddLogin(''); setAddServer(''); setAddOther('');
            setPassword('');
            setChosen(made.id);
        }
        catch (error) {
            if (alive.current)
                setAddNote(error instanceof HubError && error.message ? `The account was not added: ${error.message}.` : 'The account was not added. Check the account number and try again.');
        }
        finally {
            if (alive.current)
                setAdding(false);
        }
    };
    const choose = (id: number | null) => {
        if (!current())
            return;
        setPassword('');
        setOtp('');
        setMessage('');
        setChosen(id);
    };
    const connect = async (event: FormEvent) => {
        event.preventDefault();
        if (!current() || sending.current || !engine)
            return;
        sending.current = true;
        setMessage('');
        setHistory(null);
        const secret = password, oneTime = otp, compatibilityProfile = profile;
        setPassword('');
        setOtp('');
        setProfile('');
        try {
            if (engine === 'mt5-native')
                await provider.connect({ engine, options: { host, port: Number(port), login, password: secret, profileJson: compatibilityProfile, ...(oneTime ? { otp: oneTime } : {}), ...(tunnelConnect ? { tunnelConnect } : {}) } }, sessionSignal);
            else
                await provider.connect({ engine, options: { endpoint, login, password: secret, server } }, sessionSignal);
        }
        catch {
            if (current())
                setMessage('Could not log in. Check the details and try again.');
        }
        finally {
            if (current())
                sending.current = false;
        }
    };
    const read = async (event: FormEvent) => {
        event.preventDefault();
        if (!current() || readingNow.current || state.kind !== 'connected')
            return;
        readingNow.current = true;
        setReading(true);
        setHistory(null);
        setMessage('');
        try {
            let result: LocalHistoryResult;
            if (state.snapshot.engine === 'mt5-native') {
                const parts = date.split('-').map(Number);
                if (parts.length !== 3 || parts.some(value => !Number.isInteger(value)))
                    throw new Error('Choose a date.');
                result = await provider.readHistory({ engine: 'mt5-native', symbol, year: parts[0]!, month: parts[1]!, day: parts[2]! }, sessionSignal);
            }
            else {
                result = await provider.readHistory({ engine: 'mt5-webterminal', symbol, timeframe, fromServerSeconds: Number(from), toServerSeconds: Number(to) }, sessionSignal);
            }
            if (current())
                setHistory(result);
        }
        catch {
            if (current())
                setMessage('The candle read was not confirmed. Review the current account and time range.');
        }
        finally {
            if (current()) {
                readingNow.current = false;
                setReading(false);
            }
        }
    };
    const field = (label: string, value: string, set: (value: string) => void, type = 'text') => <label className="field">{label}<input type={type} value={value} onChange={event => {
            if (current() && !readingNow.current)
                set(event.target.value);
        }} disabled={reading} autoComplete="off" spellCheck={false}/>
    </label>;
    const snapshot = state.kind === 'connected' ? state.snapshot : null;
    const submitMarketOrder = async (side: 'buy' | 'sell') => {
        if (!snapshot || tradingBusy) return;
        const sym = tradeSymbol.trim();
        const vol = Number(tradeLots);
        if (!sym || !Number.isFinite(vol) || vol <= 0) {
            setTradeNotice('Enter a valid broker symbol and positive lot size.');
            return;
        }
        const sl = tradeSl.trim() ? Number(tradeSl) : 0;
        const tp = tradeTp.trim() ? Number(tradeTp) : 0;
        setTradingBusy(true);
        setTradeNotice('');
        try {
            if (snapshot.engine === 'mt5-native') {
                const row = snapshot.prices.quotes.find(q => q.symbol.toUpperCase() === sym.toUpperCase());
                const bid = row && 'bid' in row.price ? row.price.bid : 0;
                const ask = row && 'ask' in row.price ? row.price.ask : 0;
                const res = await provider.sendTrade({
                    engine: 'mt5-native',
                    command: { type: 'market', symbol: sym, side, volume: vol, sl, tp, comment: tradeComment.trim() },
                    bid,
                    ask,
                }, sessionSignal);
                if (res.engine === 'mt5-native') {
                    setTradeNotice(`Order sent (status ${res.value.status}, order #${res.value.order}, deal #${res.value.deal}).`);
                }
            } else {
                const res = await provider.sendTrade({
                    engine: 'mt5-webterminal',
                    symbol: sym,
                    tradeAction: 3,
                    volume: vol,
                    digits: 2,
                    tradeType: side === 'buy' ? 0 : 1,
                    price: 0,
                    sl,
                    tp,
                    comment: tradeComment.trim(),
                }, sessionSignal);
                if (res.engine === 'mt5-webterminal') {
                    setTradeNotice(`Order acknowledged (code ${res.value.code}).`);
                }
            }
        } catch (err) {
            setTradeNotice(err instanceof Error ? err.message : 'The order was refused.');
        } finally {
            setTradingBusy(false);
        }
    };
    const closeNativePosition = async (ticketStr: string, sym: string, volumeUnitsStr: string) => {
        if (!snapshot || snapshot.engine !== 'mt5-native' || tradingBusy) return;
        const ticket = Number(ticketStr);
        if (!Number.isSafeInteger(ticket) || ticket <= 0) return;
        setTradingBusy(true);
        setTradeNotice('');
        try {
            const row = snapshot.prices.quotes.find(q => q.symbol.toUpperCase() === sym.toUpperCase());
            const bid = row && 'bid' in row.price ? row.price.bid : 0;
            const ask = row && 'ask' in row.price ? row.price.ask : 0;
            const vol = Number(volumeUnitsStr) / 1e8;
            const res = await provider.sendTrade({
                engine: 'mt5-native',
                command: { type: 'close_position', ticket, ...(Number.isFinite(vol) && vol > 0 ? { volume: vol } : {}) },
                bid,
                ask,
            }, sessionSignal);
            if (res.engine === 'mt5-native') {
                setTradeNotice(`Close #${ticketStr} acknowledged (status ${res.value.status}, deal #${res.value.deal}).`);
            }
        } catch (err) {
            setTradeNotice(err instanceof Error ? err.message : 'Could not close position.');
        } finally {
            setTradingBusy(false);
        }
    };
    const inUseName = snapshot ? accountName({ login: snapshot.account.login, server: snapshot.engine === 'mt5-native' ? snapshot.account.server : snapshot.account.observed_server }) : null;
    const others = snapshot && accounts ? accounts.filter(a => accountName(a) !== inUseName) : [];
    const connecting = state.kind === 'connecting';
    const passwordForm = (account: Account, label: string, submit: string, dialog: boolean, intro?: string) => <form className="mt5-password" {...(dialog ? { role: 'alertdialog' } : {})} aria-label={label} onSubmit={event => { void logIn(event, account); }}>
        {dialog ? <p><strong>{label}</strong></p> : null}
        {intro ? <p>{intro}</p> : null}
        {field('MT5 password', password, setPassword, 'password')}
        <details><summary>My broker asks for a one-time code</summary>{field('One-time code', otp, setOtp, 'password')}</details>
        <div className="row-actions">
        <button className="button primary" disabled={!password || connecting}>{connecting ? 'Logging in…' : submit}</button>
        <button type="button" onClick={() => choose(null)}>Cancel</button>
        </div>
    </form>;
    return <section className="panel">
    <h2>{snapshot ? 'Your MT5 account' : 'Log in to MT5'}</h2>
    <p>{PASSWORD_PROMISE}</p>
 {snapshot ? <>
        <p>
        <strong>{inUseName}</strong></p>
        {directory ? <section className="mt5-switch" aria-label="Switch account">
            <h3>Switch account</h3>
            <ul className="mt5-accounts">
            <li className="is-in-use"><div className="mt5-account-row"><span>{inUseName}</span><span className="mt5-badge">In use</span></div></li>
            {others.map(account => { const name = accountName(account), words = switchWords(inUseName, name); return <li key={account.id}>
                <div className="mt5-account-row"><span>{name}</span><span className="muted small">{account.mode === 'demo' ? 'Demo' : 'Real money'}</span>
                {chosen !== account.id ? <button type="button" aria-label={words.confirm} onClick={() => choose(account.id)}>Switch</button> : null}</div>
                {chosen === account.id ? passwordForm(account, words.title, words.confirm, true, words.body) : null}
            </li>; })}
            </ul>
            {others.length === 0 ? <p className="muted small">Add another MT5 account after disconnecting to switch between them here.</p> : null}
        </section> : null}
        <dl>
        <dt>Reported balance</dt>
        <dd>{snapshot.account.balance}
        {snapshot.engine === 'mt5-webterminal' ? ` ${snapshot.account.currency}` : ''}</dd>
        <dt>Connection</dt>
        <dd>{snapshot.engine === 'mt5-native' ? 'MT5, direct from this browser' : 'MT5 web terminal, direct from this browser'}</dd>
        <dt>Open now</dt>
        <dd>{snapshot.engine === 'mt5-native' ? `${snapshot.liveBook.positions.length} positions - ${snapshot.liveBook.orders.length} orders` : snapshot.liveBook.state === 'seeded' ? `${snapshot.liveBook.positions.length} positions - ${snapshot.liveBook.orders.length} orders` : 'Awaiting the initial book'}.</dd>
        </dl>
        <button onClick={() => {
                if (!current())
                    return;
                ++revision.current;
                setHistory(null);
                void provider.disconnect();
            }}>Log out of MT5</button>
        <div className="trading-grid">
          <h3>Order ticket</h3>
          {field('Symbol', tradeSymbol, setTradeSymbol)}
          {field('Size in lots', tradeLots, setTradeLots, 'number')}
          {field('Stop loss (optional)', tradeSl, setTradeSl, 'number')}
          {field('Take profit (optional)', tradeTp, setTradeTp, 'number')}
          {field('Comment (optional)', tradeComment, setTradeComment)}
          <div className="row-actions">
            <button type="button" className="button primary" disabled={tradingBusy} onClick={() => { void submitMarketOrder('buy'); }}>
              {tradingBusy ? 'Sending…' : 'Buy at market'}
            </button>
            <button type="button" className="button" disabled={tradingBusy} onClick={() => { void submitMarketOrder('sell'); }}>
              {tradingBusy ? 'Sending…' : 'Sell at market'}
            </button>
          </div>
          {tradeNotice ? <p role="status">{tradeNotice}</p> : null}
        </div>
        {snapshot.engine === 'mt5-native' && snapshot.liveBook.positions.length > 0 ? (
          <div className="table-scroll">
            <table>
              <caption>Open trades</caption>
              <thead>
                <tr><th>Ticket</th><th>Symbol</th><th>Volume</th><th>Open</th><th>SL / TP</th><th>Action</th></tr>
              </thead>
              <tbody>
                {snapshot.liveBook.positions.map(pos => (
                  <tr key={pos.position}>
                    <td>{pos.position}</td>
                    <td>{pos.symbol}</td>
                    <td>{pos.volume_lots}</td>
                    <td>{pos.price_open}</td>
                    <td>{pos.sl} / {pos.tp}</td>
                    <td>
                      <button type="button" disabled={tradingBusy} onClick={() => { void closeNativePosition(pos.position, pos.symbol, pos.volume_units); }}>
                        Close
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : null}
 <form className="trading-grid" onSubmit={event => { void read(event); }}>
        <h3>Read broker candles</h3>{field('Broker market', symbol, setSymbol)}
            {snapshot.engine === 'mt5-native' ? field('Broker date', date, setDate, 'date') : <>
            <label className="field">Timeframe<select value={timeframe} disabled={reading} onChange={event => {
                const selected = WEB_TIMEFRAMES.find(value => value === event.target.value);
                if (current() && !readingNow.current && selected) {setTimeframe(selected); setHistory(null);}
            }}>{WEB_TIMEFRAMES.map(value => <option key={value}>{value}</option>)}</select></label>
            <p className="muted small">Use the broker-reported whole-second time range. These clocks have not been normalized to UTC.</p>{field('Start broker seconds', from, setFrom)}
            {field('End broker seconds', to, setTo)}</>}<button disabled={reading || !symbol}>{reading ? 'Reading candles...' : snapshot.engine === 'mt5-native' ? 'Read minute candles' : 'Read broker candles'}</button>
        </form>
        </> : directory ? <div className="mt5-connect">
        <section aria-label="Your MT5 accounts">
        <h3>Your MT5 accounts</h3>
        {accounts === null && !accountsError ? <p role="status">Loading your MT5 accounts…</p> : null}
        {accountsError ? <p role="alert">{accountsError}</p> : null}
        {accounts && accounts.length === 0 ? <p>No MT5 account yet. Add yours to log in.</p> : null}
        <ul className="mt5-accounts">{(accounts ?? []).map(account => { const name = accountName(account); return <li key={account.id} aria-label={name}>
            <div className="mt5-account-row"><span><strong>{account.login}</strong> {account.server}</span><span className="muted small">{account.mode === 'demo' ? 'Demo' : 'Real money'}</span>
            {chosen !== account.id ? <button type="button" className="button primary" onClick={() => choose(account.id)}>Log in</button> : null}</div>
            {chosen === account.id ? passwordForm(account, `Log in to ${name}`, 'Log in', false) : null}
        </li>; })}</ul>
        </section>
        <form className="mt5-add" aria-label="Add an MT5 account" onSubmit={event => { void addAccount(event); }}>
        <h3>Add an MT5 account</h3>
        <label className="field">Account number<input inputMode="numeric" value={addLogin} onChange={event => setAddLogin(event.target.value)} autoComplete="off" spellCheck={false}/></label>
        <label className="field">Server<select value={addServer} onChange={event => setAddServer(event.target.value)}>
            <option value="">Choose your server</option>
            {BROKER_SERVERS.map(server => <option key={server} value={server}>{server}</option>)}
            <option value="other">My server is not listed</option>
        </select></label>
        {addServer === 'other' ? <div className="field">
            <label className="field">Server name, exactly as MT5 shows it<input value={addOther} onChange={event => setAddOther(event.target.value)} placeholder="Search any MT5 broker (e.g. Vantage, FTMO, ICMarkets…)" autoComplete="off" spellCheck={false}/></label>
            {searchingServers ? <p className="muted small">Searching global MT5 broker directory…</p> : null}
            {serverResults.length > 0 ? <ul className="mt5-accounts" aria-label="Matching MT5 servers">
                {serverResults.slice(0, 8).map(srv => <li key={srv.name}>
                    <button type="button" className="button" onClick={() => { setAddOther(srv.name); setServerResults([]); }}>
                        {srv.name}{srv.company ? ` · ${srv.company}` : ''}
                    </button>
                </li>)}
            </ul> : null}
        </div> : null}
        <label className="field">Account type<select value={addMode} onChange={event => setAddMode(event.target.value === 'real' ? 'real' : 'demo')}>
            <option value="demo">Demo</option>
            <option value="real">Real money</option>
        </select></label>
        <button disabled={adding}>{adding ? 'Adding…' : 'Add account'}</button>
        {addNote ? <p role="alert">{addNote}</p> : null}
        <p className="muted small">We keep the account number and server so you only type your MT5 password. The password is never kept.</p>
        </form>
        </div> : <details className="mt5-advanced"><summary>Advanced</summary>
        <p className="muted small">Sign in to log in with only your MT5 password. Without signing in, enter the connection details your provider gave you.</p>
        <form className="trading-grid" onSubmit={event => { void connect(event); }}>
        <label className="field">Connection<select value={engine} onChange={event => {
                if (!current())
                    return;
                const value = event.target.value;
                if (value !== '' && value !== 'mt5-native' && value !== 'mt5-webterminal')
                    return;
                ++revision.current;
                sending.current = false;
                readingNow.current = false;
                setReading(false);
                void provider.disconnect();
                setEngine(value);
                setPassword('');
                setOtp('');
                setProfile('');
                setMessage('');
            }}>
        <option value="">Choose a connection</option>
        <option value="mt5-native">MT5</option>
        <option value="mt5-webterminal">MT5 web terminal</option>
        </select>
        </label>{engine ? <>{field('Account number', login, setLogin)}
            {field('MT5 password', password, setPassword, 'password')}
                {engine === 'mt5-native' ? <>{field('Server address', host, setHost)}
                {field('Port', port, setPort)}
                {field('One-time code, if required', otp, setOtp, 'password')}<details open><summary>Connection settings (needed)</summary><label className="field">Connection settings<textarea required value={profile} onChange={event => {
                        if (current())
                            setProfile(event.target.value);
                    }} disabled={reading} autoComplete="off" spellCheck={false}/>
                </label>
                <p className="muted small">Paste the connection settings your provider gave you for this server.</p></details>
                </> : <>{field('Web terminal address', endpoint, setEndpoint)}
                {field('Server', server, setServer)}</>}<button disabled={state.kind === 'connecting' || !password || !login || (engine === 'mt5-native' && (!profile.trim() || !host.trim()))}>{state.kind === 'connecting' ? 'Logging in…' : 'Log in'}</button>
            </> : null}</form></details>}
 {state.kind === 'failed' ? <p role="alert">{state.message}</p> : null}
    {message ? <p role="alert">{message}</p> : null}
        {history ? <>
        <p>{history.value.history.candles.length} candles returned. The newest candle may still be forming.</p>
        <LocalCandleChart history={history}/>
        <div className="table-scroll local-candle-table" tabIndex={0} role="region" aria-label="Broker candle history">
        <table>
        <caption>Latest {Math.min(160,history.value.history.candles.length)} returned candles · exact broker values</caption>
        <thead>
        <tr>
        <th>Broker time</th>
        <th>Open</th>
        <th>High</th>
        <th>Low</th>
        <th>Close</th>
        </tr>
        </thead>
        <tbody>{history.value.history.candles.slice(-160).map(bar => <tr key={bar.server_seconds}>
            <td>{bar.server_seconds}</td>
            <td>{bar.open}</td>
            <td>{bar.high}</td>
            <td>{bar.low}</td>
            <td>{bar.close}</td>
            </tr>)}</tbody>
        </table>
        </div>
        </> : null}</section>;
}
