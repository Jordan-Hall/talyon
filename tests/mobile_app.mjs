// Logic regressions using the shipped scripts, without a browser or broker.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';

export async function runTests(root) {
  const source = await readFile(`${root}/mobile/assets/app.js`, 'utf8');
  const recovery = await readFile(`${root}/mobile/assets/preview.js`, 'utf8');
  let passed = 0;
  class Element {
    constructor() { this.value = ''; this.textContent = ''; this.disabled = false; this.children = []; this.listeners = {}; this.classes = new Set(); this.classList = { add: (...s) => s.forEach(x => this.classes.add(x)), remove: (...s) => s.forEach(x => this.classes.delete(x)), toggle: (s, on) => on ? this.classes.add(s) : this.classes.delete(s) }; }
    append(...children) { this.children.push(...children); }
    replaceChildren(...children) { this.children = children; }
    addEventListener(type, handler) { this.listeners[type] = handler; }
  }
  function app() {
    const elements = new Map(), storage = new Map();
    const sandbox = { console, Number, Date, Math, JSON, Promise, AbortController,
      Headers: class { constructor() { this.values = {}; } set(k,v) { this.values[k] = v; } has(k) { return k in this.values; } },
      crypto: {randomUUID: () => 'test-id'}, navigator: {},
      sessionStorage: {getItem: k => storage.get(k) ?? null, setItem: (k,v) => storage.set(k,v), removeItem: k => storage.delete(k), key: i => [...storage.keys()][i], get length() { return storage.size; }},
      document: {hidden: false, addEventListener() {}, createElement: () => new Element(), getElementById(id) { if (!elements.has(id)) elements.set(id,new Element()); return elements.get(id); }},
      setTimeout: () => 1, clearTimeout() {}, setInterval: () => 1, clearInterval() {},
      confirm: () => false, addEventListener() {}, prompt: () => '', fetch: async () => { throw Error('offline'); }
    };
    sandbox.window = sandbox;
    const context = vm.createContext(sandbox);
    vm.runInContext(source, context);
    return { context, elements, storage, run: text => vm.runInContext(text,context) };
  }
  const response = data => ({ok:true,status:200,json:async()=>data});
  const status = {symbols:{XAUUSD:{connected:true,account:{equity:100,currency:'USD'},positions:[]},BTCUSD:{connected:true,account:{equity:100,currency:'USD'},positions:[]}}};
  {
    const a = app(); a.elements.get('tokenInput').value = 'x'.repeat(32);
    await a.context.connect();
    assert.equal(a.run('state.token'), '');
    assert.equal(a.elements.get('appPanel').classes.has('hidden'), true); passed++;
  }
  {
    const a = app(); a.elements.get('tokenInput').value = 'x'.repeat(32); a.context.fetch = async () => response(status);
    await a.context.connect();
    assert.equal(a.elements.get('accountEquity').textContent, 'USD 100.00'); // account is not counted twice
    assert.equal(a.elements.get('appPanel').classes.has('hidden'), false); passed++;
  }
  {
    const a = app(); a.run("state.token = 'old'"); let resolve;
    a.context.fetch = () => new Promise(r => {resolve = r;});
    const pending = a.context.refresh(); a.context.disconnect(); resolve(response(status)); await pending;
    assert.equal(a.run('state.status'), null); assert.equal(a.elements.get('symbolGrid').children.length,0); passed++;
  }
  {
    const a = app(); const value = a.context.optionalPricePrompt('Take profit',2000);
    assert.equal(value.cancelled,true); passed++;
  }
  {
    const a = app(); a.context.renderStatus(status); let previews = 0, resolve;
    for (const [id,value] of Object.entries({tradeSymbol:'XAUUSD',orderType:'market',riskPct:'0.5',stopLoss:'1990',takeProfit:'0'})) a.context.document.getElementById(id).value = value;
    a.context.fetch = () => {previews++; return new Promise(r => {resolve = r;});};
    const first = a.context.submitTrade('BUY'); await a.context.submitTrade('BUY');
    assert.equal(previews,1); resolve(response({volume:.01,ask:2000,risk_cash:10})); await first;
    assert.equal(a.run('state.busy'),false); assert.equal(a.elements.get('buyButton').disabled,false); passed++;
  }
  {
    const a = app(); a.storage.set('goldDeskPending:old', JSON.stringify({path:'/api/v1/trade', options:{method:'POST'}}));
    let writes = 0;
    a.context.fetch = async (_path,options) => { if(options.method === 'POST') writes++; return {ok:false,status:404,json:async()=>({detail:'command_not_found'})};};
    vm.runInContext(recovery,a.context); await a.context.recoverPendingMutations();
    assert.equal(writes,0); assert.equal(a.storage.has('goldDeskPending:old'),true); passed++;
  }
  {
    const a = app(); a.run("state.token='x'; state.pointerDown=true"); let calls = 0;
    a.context.fetch = async () => { calls++; return response(status); }; await a.context.refresh();
    assert.equal(calls,0); passed++;
  }
  {
    const a = app(); a.run("state.token='x'"); a.context.renderStatus(status); await a.context.refresh();
    assert.equal(a.run('state.status'),null); assert.equal(a.elements.get('connectionNotice').classes.has('hidden'),false); passed++;
  }
  return {passed};
}
