import {useCallback, useEffect, useMemo, useState} from 'react';
import {useApp} from '../app/context';
import {Link} from '../app/router';
import {object, str} from '../api/decode';
import {LocalAccountProvider} from '../api/local-account-provider';
import type {NativeTunnelConnector} from '../api/native-socket';
import {LocalAccountPanel, type Mt5Directory} from '../components/LocalAccountPanel';
import {Page} from '../ui/ui';
import '../trading/trading.css';
import './trading-local.css';

const tunnelTicketDecoder = object({ ticket: str, path: str });

export function LocalTradingPage() {
  const {hub, user, brand} = useApp();
  // What the brand account knows about the member's MT5 accounts: numbers, servers and the
  // broker's connection details. The MT5 password is never part of any of these requests.
  const directory = useMemo<Mt5Directory>(() => ({
    accounts: () => hub.accounts(),
    addAccount: account => hub.addAccount(account),
    nativeProfile: id => hub.nativeProfile(id),
    searchMt5Servers: q => hub.searchMt5Servers(q),
  }), [hub]);
  const context = hub.session.reviewContext;
  const [owner, setOwner] = useState<{
    context: object;
    member: number;
    tenant: string;
    provider: LocalAccountProvider;
    controller: AbortController;
  } | null>(null);

  const tunnelConnect = useCallback<NativeTunnelConnector>(async (host, port) => {
    const res = await hub.call('/v1/trading/tunnel-ticket', tunnelTicketDecoder, {
      method: 'POST',
      body: { host, port },
    });
    const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
    return `${proto}//${window.location.host}${res.path}`;
  }, [hub]);

  useEffect(() => {
    if (!user) return;
    const controller = new AbortController();
    const provider = new LocalAccountProvider();
    const retire = () => {
      controller.abort();
      void provider.disconnect();
    };
    const unsubscribe = hub.session.subscribe(member => {
      if (hub.session.reviewContext !== context || member?.id !== user.id || member.tenant_id !== user.tenant_id) retire();
    });
    if (hub.session.reviewContext !== context || hub.session.currentUser?.id !== user.id || hub.session.currentUser.tenant_id !== user.tenant_id) retire();
    setOwner({context, member: user.id, tenant: user.tenant_id, provider, controller});
    return () => { unsubscribe(); retire(); };
  }, [hub, context, user?.id, user?.tenant_id]);

  const current = owner && user && owner.context === context && owner.member === user.id
    && owner.tenant === user.tenant_id && !owner.controller.signal.aborted;
  return <div className="local-account-workspace"><Page title="MT5 accounts" intro="Log in to your MT5 account and trade from this browser.">
    <p><Link to="/trade" className="button">Trades</Link> <Link to="/chart" className="button">Chart</Link> <Link to="/paper" className="button">Paper practice</Link></p>
    {!user ? <p>Sign in to log in to your MT5 account.</p>
      : current ? <LocalAccountPanel provider={owner.provider} sessionSignal={owner.controller.signal} tunnelConnect={tunnelConnect} directory={directory} brandName={brand.name}/>
      : <p role="status">Getting ready…</p>}
  </Page></div>;
}
