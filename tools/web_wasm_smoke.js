const button = document.getElementById('run-check');
const overall = document.getElementById('overall');
const result = (name, text) => { document.getElementById(`${name}-result`).textContent = text; };

button.addEventListener('click', async () => {
  button.disabled = true;
  overall.textContent = 'Checking production WASM artifacts…';
  for (const name of ['policy', 'native', 'webterm', 'ledger', 'preflight', 'studies', 'markup']) result(name, 'Pending this run.');
  try {
    const response = await fetch('/.vite/manifest.json');
    if (!response.ok) throw new Error('Build manifest unavailable.');
    const manifest = await response.json();
    const entry = source => {
      const file = manifest[source]?.file;
      if (typeof file !== 'string' || !file.startsWith('assets/') || !file.endsWith('.js')) throw new Error('Missing production entry.');
      return `/${file}`;
    };
    const [engines, policy] = await Promise.all([
      import(entry('src/wasm/engines.ts')),
      import(entry('src/wasm/policy.ts')),
    ]);

    const spec = { symbol: 'XAUUSD', digits: 2, point: 0.01, tick_size: 0.01, tick_value: 1,
      volume_min: 0.01, volume_step: 0.01, volume_max: 100, contract_size: 100, stops_level_points: 0, freeze_level_points: 0 };
    const calculation = await policy.evaluateExecutionPolicy(JSON.stringify({ operation: 'protected_entry_risk',
      command: { type: 'market', symbol: 'XAUUSD', side: 'buy', volume: 0.01, sl: 1990, tp: 0 },
      snapshot: { login: 1, server: 'Synthetic', currency: 'USD', balance: 100, equity: 100,
        margin: 0, margin_free: 100, margin_level: 0, positions: [], orders: [], specs: { XAUUSD: spec },
        quotes: { XAUUSD: { symbol: 'XAUUSD', bid: 2000, ask: 2000.2, time_ms: 0 } }, timestamp_ms: 0 },
    }));
    if (!calculation.ok || calculation.result.kind !== 'protected_entry_risk' || Math.abs(calculation.result.risk_cash - 10.2) > 1e-12) throw new Error('Shared policy result did not match the fixture.');
    const payload = '{"ticket":9223372036854775807,"type":"cancel_order"}';
    const receipt = { account: 'SyntheticAccount', payload, stored: {
      account: 'SyntheticAccount', payload, status: 'succeeded',
      result_json: '{"ok":true,"order":9223372036854775807}', error: null,
    } };
    const replay = await policy.evaluateReceiptStart(JSON.stringify(receipt));
    if (!replay.ok || replay.decision.kind !== 'replay'
      || !replay.decision.result_json.includes('9223372036854775807')) throw new Error('Receipt replay lost the exact trade identifier.');
    const unresolved = await policy.evaluateReceiptStart(JSON.stringify({ ...receipt,
      stored: { ...receipt.stored, status: 'dispatching', result_json: null },
    }));
    if (!unresolved.ok || unresolved.decision.kind !== 'uncertain') throw new Error('An unresolved receipt became eligible for dispatch.');
    result('policy', 'Passed: local market risk 10.20, exact receipt replay and unresolved receipt hold.');

    const preflight = await import(entry('src/wasm/preflight.ts'));
    const snapshot = { login: 1, server: 'Synthetic', currency: 'USD', balance: 100, equity: 100,
      margin: 0, margin_free: 100, margin_level: 0, positions: [], orders: [], specs: { XAUUSD: spec },
      quotes: { XAUUSD: { symbol: 'XAUUSD', bid: 2000, ask: 2000.2, time_ms: 1000 } }, timestamp_ms: 1000 };
    const command = { type: 'market', symbol: 'XAUUSD', side: 'buy', volume: 0.01, sl: 1990, tp: 0 };
    const review = { command, id: 'synthetic', declared_risk: null, snapshot, snapshot_age_ms: 0,
      now_ms: 1000, max_stale_ms: 5000, max_quote_age_ms: 60000, signal_daily_loss_pct: 5,
      day_start_equity: 100, forbid_hedging: true, allow_hedging: false, uncertain: [], one_click: false };
    const checked = await preflight.evaluateEntryPreflight(JSON.stringify(review));
    const stale = await preflight.evaluateEntryPreflight(JSON.stringify({ ...review, snapshot_age_ms: 5001 }));
    const capped = await preflight.evaluateAdmissionCap(JSON.stringify({ strategies: [], snapshot, command,
      id: 'synthetic', automatic: false, base_cap: 5, committed: 0, actual_risk: 10.2 }));
    if (!checked.ok || checked.decision.kind !== 'entry' || Math.abs(checked.decision.risk_cash - 10.2) > 1e-12
      || !stale.ok || stale.decision.kind !== 'refused' || stale.decision.refusal.kind !== 'stale'
      || stale.decision.refusal.reason !== '5001' || !capped.ok || capped.cap_cash !== 5) throw new Error('Shared entry checks did not match native policy.');
    result('preflight', 'Passed: protected risk, stale-book refusal and unchanged manual cap. No dispatch authority.');

    const studies = await import(entry('src/wasm/studies.ts'));
    for (const kind of ['ema', 'sma']) {
      const samples = await studies.computeChartStudy(kind, 3, [1, 2, 3, 4, 5]);
      if (JSON.stringify(samples.values) !== '[null,null,2,3,4]') throw new Error('Chart study warmup or calculation changed.');
    }
    const oscillator = await studies.computeChartStudy('rsi', 14, new Array(20).fill(10));
    if (oscillator.values.slice(0, 14).some(value => value !== null)
      || oscillator.values.slice(14).some(value => value !== 50)) throw new Error('RSI study did not preserve native warmup.');
    result('studies', 'Passed: native EMA, SMA and RSI formulas with explicit warmup gaps.');

    const markupModule = await import(entry('src/wasm/markup.ts'));
    const annotations = await markupModule.computeChartMarkup({symbol:'XAUUSD',timeframe:'M5',spec,config:{},
      ranker:{weights:[0.6,-1.2,1,1.5,0,0],bias:-1.5,samples:0},
      bars:Array.from({length:120},(_,index)=>{const price=100+Math.sin(index*Math.PI/10)*5+index*0.02;
        return {time:1700000000+index*300,open:price,high:price+0.2,low:price-0.2,close:price,volume:100};})});
    if (!Array.isArray(annotations.swings) || annotations.swings.length < 5 || !Array.isArray(annotations.levels) || !annotations.levels.length) throw new Error('Local automatic chart annotations did not match the fixture.');
    result('markup','Passed: native swing, level, structure and session analysis runs locally in WASM.');

    const native = await engines.loadNativeCodec();
    const decoder = new native.NativeFrameDecoder();
    let session;
    try {
      decoder.feed(native.native_frame(51, 7, 2, new Uint8Array([11, 22, 33])));
      const packet = decoder.next();
      if (!packet) throw new Error('Native packet missing.');
      try {
        if (packet.command !== 51 || packet.sequence !== 7 || packet.flags !== 2 || packet.body.join(',') !== '11,22,33') throw new Error('Native packet did not match the fixture.');
      } finally { packet.free(); }
      const login = '18446744073709551615';
      session = new native.NativeReadSession(login, 'SyntheticPassword', `{"client_build":6182,"server_build":5830,"environment":"browser-smoke","account":{"login":${login},"mode":"demo","server":"SyntheticBroker-Demo"}}`);
      if (session.hello(9, 2).byteLength <= 8) throw new Error('Native hello was not prepared.');
      result('native', 'Passed: framed bytes and full-width session initialization.');
    } finally {
      session?.close(); session?.free(); decoder.close(); decoder.free();
    }

    const webterm = await engines.createWebTerminalCodec();
    try {
      const request = webterm.auth_request();
      const staticKey = new Uint8Array([
        0x02, 0xde, 0x02, 0xa1, 0xa6, 0x5c, 0xc7, 0x94, 0x68, 0x4f, 0xcb, 0xea, 0x1e, 0xcb, 0x0f, 0xd7,
        0x4a, 0xe6, 0x57, 0xe4, 0x36, 0x62, 0xc1, 0x1e, 0xee, 0x88, 0x5d, 0x2f, 0xd6, 0x4f, 0x49, 0x64,
      ]);
      const key = await crypto.subtle.importKey('raw', staticKey, { name: 'AES-CBC' }, false, ['decrypt']);
      const plaintext = new Uint8Array(await crypto.subtle.decrypt({ name: 'AES-CBC', iv: new Uint8Array(16) }, key, request.subarray(8)));
      // The first two bytes are random; command zero and its 64-byte payload are fixed.
      if (new DataView(request.buffer, request.byteOffset).getUint32(0, true) !== request.byteLength - 8
        || plaintext.byteLength !== 68 || plaintext[2] !== 0 || plaintext[3] !== 0
        || !plaintext.subarray(4).every(byte => byte === 0)) throw new Error('WebTerminal authentication payload did not match the fixture.');
      result('webterm', 'Passed: browser WebCrypto validates the Rust authentication payload.');
    } finally { webterm.close(); webterm.free(); }
    const ledger = await import(entry('src/wasm/ledger-verification.ts'));
    const storage = await ledger.verifyBrowserLedger();
    if (!Array.isArray(storage.checks) || storage.checks.length === 0) throw new Error('Browser storage verification did not run.');
    result('ledger', `Passed: ${storage.checks.length} real IndexedDB checks. ${storage.checks.join('; ')}.`);
    overall.textContent = 'Production WASM and durable browser receipt checks passed. No broker connection or trade was attempted.';
  } catch (error) {
    overall.textContent = `Check failed: ${error instanceof Error ? error.message : 'WASM verification failed.'}`;
  } finally { button.disabled = false; }
});
