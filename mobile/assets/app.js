const state = {
  token: sessionStorage.getItem("goldDeskToken") || "",
  status: null,
  timer: null,
  busy: false,
  refreshing: false,
  mutating: false,
  pointerDown: false,
  generation: 0,
};

const $ = (id) => document.getElementById(id);
const loginPanel = $("loginPanel");
const appPanel = $("appPanel");
const tokenInput = $("tokenInput");
const connectionBadge = $("connectionBadge");
const symbolGrid = $("symbolGrid");
const commandList = $("commandList");
const toast = $("toast");

function money(value, currency = "") {
  if (value === null || value === undefined || Number.isNaN(Number(value))) return "—";
  return `${currency ? `${currency} ` : ""}${Number(value).toFixed(2)}`;
}

function price(value) {
  if (value === null || value === undefined || Number.isNaN(Number(value))) return "—";
  return Number(value).toLocaleString(undefined, { minimumFractionDigits: 2, maximumFractionDigits: 2 });
}

function pctR(value) {
  if (value === null || value === undefined || Number.isNaN(Number(value))) return "—";
  const number = Number(value);
  return `${number >= 0 ? "+" : ""}${number.toFixed(2)}R`;
}

function uid(prefix = "mobile") {
  const random = crypto.randomUUID ? crypto.randomUUID() : `${Date.now()}-${Math.random()}`;
  return `${prefix}-${random}`;
}

function showToast(message, error = false) {
  toast.textContent = message;
  toast.classList.remove("hidden", "error");
  if (error) toast.classList.add("error");
  clearTimeout(showToast.timer);
  showToast.timer = setTimeout(() => toast.classList.add("hidden"), 4200);
  if (navigator.vibrate) navigator.vibrate(error ? [60, 50, 60] : 35);
}

async function api(path, options = {}) {
  const requestToken = state.token;
  const controller = new AbortController();
  const deadline = setTimeout(() => controller.abort(), 12000);
  const headers = new Headers(options.headers || {});
  if (state.token) headers.set("Authorization", `Bearer ${state.token}`);
  if (options.body && !headers.has("Content-Type")) headers.set("Content-Type", "application/json");
  let response;
  try { response = await fetch(path, { ...options, headers, signal: controller.signal, cache: "no-store" }); }
  finally { clearTimeout(deadline); }
  let payload = null;
  try { payload = await response.json(); } catch { payload = null; }
  if (response.status === 401) {
    if (state.token === requestToken) disconnect("Authentication expired");
    throw new Error("unauthorized");
  }
  if (!response.ok) throw new Error(payload?.detail || payload?.error || `${response.status} ${response.statusText}`);
  return payload;
}

async function mutation(path, body = null, prefix = "cmd", key = null) {
  if (state.mutating) throw new Error("A command is already being submitted");
  const idempotencyKey = key || uid(prefix);
  const options = { method: "POST", headers: { "Idempotency-Key": idempotencyKey } };
  if (body !== null) options.body = JSON.stringify(body);
  state.mutating = true;
  sessionStorage.setItem(`goldDeskPending:${idempotencyKey}`, JSON.stringify({ commandId: idempotencyKey }));
  try {
    const result = await api(path, options);
    sessionStorage.removeItem(`goldDeskPending:${idempotencyKey}`);
    return result;
  } finally { state.mutating = false; }
}

function loginView(connected) {
  loginPanel.classList.toggle("hidden", connected);
  appPanel.classList.toggle("hidden", !connected);
  connectionBadge.textContent = connected ? "CONNECTED" : "OFFLINE";
  connectionBadge.className = connected ? "badge good" : "badge muted";
}

function disconnect(message = "Disconnected") {
  state.generation += 1;
  state.token = "";
  state.status = null;
  symbolGrid.replaceChildren();
  commandList.replaceChildren();
  sessionStorage.removeItem("goldDeskToken");
  clearInterval(state.timer);
  state.timer = null;
  loginView(false);
  showToast(message, message !== "Disconnected");
}

async function connect() {
  if (state.busy) return;
  const token = tokenInput.value.trim();
  if (token.length < 32) { showToast("Token is too short", true); return; }
  state.token = token;
  const generation = ++state.generation;
  state.busy = true;
  $("connectButton").disabled = true;
  try {
    const payload = await api("/api/v1/status");
    if (generation !== state.generation) return;
    renderStatus(payload);
    sessionStorage.setItem("goldDeskToken", token);
    tokenInput.value = "";
    loginView(true);
    renderStatus(payload);
    if (typeof recoverPendingMutations === "function") recoverPendingMutations();
    if (!state.timer) state.timer = setInterval(refresh, 1000);
  } catch (error) {
    if (generation !== state.generation) return;
    disconnect("Connection failed");
    showToast(`Connect failed: ${error.message}`, true);
  } finally { state.busy = false; $("connectButton").disabled = false; }
}

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function actionButton(text, className, handler) {
  const button = el("button", className, text);
  button.addEventListener("click", async () => {
    if (button.disabled) return;
    button.disabled = true;
    try { await handler(); } catch (error) { showToast(error.message, true); }
    finally { button.disabled = false; }
  });
  return button;
}

function metric(label, value, className = "") {
  const node = el("div", "metric");
  node.append(el("span", "", label), el("strong", className, value));
  return node;
}

function optionalPricePrompt(label, current) {
  const value = window.prompt(`${label} (0 = none)`, String(current || 0));
  if (value === null) return { cancelled: true, value: null };
  const parsed = Number(value);
  if (!value.trim() || !Number.isFinite(parsed) || parsed < 0) {
    showToast(`${label} must be a valid non-negative number`, true);
    return { cancelled: true, value: null };
  }
  return { cancelled: false, value: parsed };
}

async function editProtection(symbol, position) {
  const stop = optionalPricePrompt("Stop loss", position.stop_loss);
  if (stop.cancelled) return;
  if (stop.value <= 0) { showToast("A protective stop is required", true); return; }
  const target = optionalPricePrompt("Take profit", position.take_profit || 0);
  if (target.cancelled) return;
  if (!confirm(`Update #${position.ticket}?\nSL: ${price(stop.value)}\nTP: ${target.value ? price(target.value) : "none"}`)) return;
  await queueCommand(`/api/v1/${symbol}/positions/${position.ticket}/protection`, { stop_loss: stop.value, take_profit: target.value }, "protect");
}

function renderPosition(symbol, position) {
  const node = el("div", "position");
  const head = el("div", "position-head");
  const sideClass = position.side === "BUY" ? "side-buy" : "side-sell";
  head.append(
    el("strong", sideClass, `${position.side} ${position.volume}`),
    el("strong", position.r_value >= 0 ? "pnl-positive" : "pnl-negative", pctR(position.r_value)),
  );
  node.append(head);
  node.append(el("div", "meta", `#${position.ticket} · entry ${price(position.entry_price)} · SL ${price(position.stop_loss)} · TP ${position.take_profit ? price(position.take_profit) : "none"}`));
  if (position.profit !== null && position.profit !== undefined) node.append(el("div", "meta", `Broker P/L ${money(position.profit)}`));
  const actions = el("div", "position-actions");
  actions.append(
    actionButton("Close", "sell", async () => {
      if (!confirm(`Close ${symbol} position #${position.ticket}?`)) return;
      await queueCommand(`/api/v1/${symbol}/positions/${position.ticket}/close`, null, "close");
    }),
    actionButton("Breakeven", "secondary", async () => queueCommand(`/api/v1/${symbol}/positions/${position.ticket}/breakeven`, null, "be")),
    actionButton("Close 50%", "secondary", async () => queueCommand(`/api/v1/${symbol}/positions/${position.ticket}/partial`, { fraction: 0.5 }, "partial")),
    actionButton("SL / TP", "secondary", async () => editProtection(symbol, position)),
  );
  node.append(actions);
  return node;
}

function renderOrder(symbol, order) {
  const node = el("div", "order");
  const head = el("div", "order-head");
  head.append(
    el("strong", order.side === "BUY" ? "side-buy" : "side-sell", `${order.side} LIMIT ${order.volume}`),
    el("strong", "", price(order.price)),
  );
  node.append(head, el("div", "meta", `#${order.ticket} · SL ${price(order.stop_loss)} · TP ${order.take_profit ? price(order.take_profit) : "none"}`));
  const actions = el("div", "order-actions");
  actions.append(actionButton("Cancel", "sell", async () => {
    if (!confirm(`Cancel ${symbol} order #${order.ticket}?`)) return;
    await queueCommand(`/api/v1/${symbol}/orders/${order.ticket}/cancel`, null, "cancel");
  }));
  node.append(actions);
  return node;
}

function renderSymbol(symbol, data) {
  const card = el("section", `panel symbol-card${data.connected ? "" : " disconnected"}`);
  const head = el("div", "symbol-head");
  const title = el("div");
  title.append(el("div", "eyebrow", data.connected ? "LIVE STATE" : "STALE/OFFLINE"), el("h2", "", symbol));
  head.append(title, el("div", data.connected ? "badge good" : "badge bad", data.connected ? "LIVE" : "OFFLINE"));
  card.append(head);
  const quote = el("div", "price");
  quote.textContent = price(data.bid);
  quote.append(el("small", "", ` / ${price(data.ask)}`));
  card.append(quote);
  const account = data.account || {};
  const currency = account.currency || "";
  const daily = Number(account.daily_realized_pnl || 0);
  const metrics = el("div", "metric-grid");
  metrics.append(
    metric("Equity", money(account.equity, currency)),
    metric("Daily", money(account.daily_realized_pnl, currency), daily >= 0 ? "pnl-positive" : "pnl-negative"),
    metric("Spread", price(data.spread)),
  );
  card.append(metrics);
  const controls = el("div", "controls");
  controls.append(
    actionButton(data.auto_entries_paused ? "Resume auto" : "Pause auto", "secondary", async () => directPost(`/api/v1/${symbol}/auto/${data.auto_entries_paused ? "resume" : "pause"}`)),
    actionButton(data.new_entries_locked ? "Unlock entries" : "Lock entries", data.new_entries_locked ? "secondary" : "ghost", async () => directPost(`/api/v1/${symbol}/${data.new_entries_locked ? "unlock" : "lock"}`)),
    actionButton("Flatten", "sell", async () => {
      if (!confirm(`Flatten ALL ${symbol} positions and pending orders?`)) return;
      await queueCommand(`/api/v1/${symbol}/flatten`, null, "flatten");
    }),
  );
  card.append(controls);
  const positions = el("div", "position-list");
  positions.append(el("div", "label", `Positions · ${(data.positions || []).length}`));
  for (const position of data.positions || []) positions.append(renderPosition(symbol, position));
  if (!data.positions?.length) positions.append(el("p", "empty-state", "No open positions"));
  card.append(positions);
  const orders = el("div", "order-list");
  orders.append(el("div", "label", `Pending orders · ${(data.orders || []).length}`));
  for (const order of data.orders || []) orders.append(renderOrder(symbol, order));
  if (!data.orders?.length) orders.append(el("p", "empty-state", "No pending orders"));
  card.append(orders);
  return card;
}

function renderCommands(commands) {
  commandList.replaceChildren();
  if (!commands?.length) { commandList.append(el("div", "meta", "No commands yet")); return; }
  for (const command of commands.slice(0, 20)) {
    const node = el("div", "command");
    const head = el("div", "position-head");
    const statusClass = command.status === "uncertain" ? "status-failed" : `status-${command.status}`;
    head.append(el("strong", "", `${command.symbol} · ${command.action}`), el("strong", statusClass, command.status.toUpperCase()));
    node.append(head);
    const detail = command.error || command.result?.error || command.result?.position_ticket || command.result?.order_ticket || command.command_id;
    node.append(el("div", "meta", String(detail)));
    if (command.status === "uncertain") node.append(el("div", "meta warning-text", "Broker outcome is uncertain. Check live broker state before taking another action."));
    commandList.append(node);
  }
}

function renderStatus(payload) {
  state.status = payload;
  $("serverTime").textContent = payload.server_time ? new Date(payload.server_time).toLocaleTimeString() : "—";
  symbolGrid.replaceChildren();
  const symbols = payload.symbols || {};
  const entries = Object.values(symbols);
  const account = entries.find(s => s.connected && s.account)?.account || entries.find(s => s.account)?.account;
  $("accountEquity").textContent = account ? money(account.equity, account.currency) : "—";
  $("accountDaily").textContent = account ? money(account.daily_realized_pnl, account.currency) : "—";
  $("accountDaily").className = Number(account?.daily_realized_pnl) < 0 ? "pnl-negative" : "pnl-positive";
  $("accountPositions").textContent = String(entries.reduce((n, s) => n + (s.positions?.length || 0), 0));
  $("accountContext").textContent = account ? "Broker-reported account · shared across your symbols" : "Waiting for broker state";
  let anyConnected = false;
  for (const [symbol, data] of Object.entries(symbols)) {
    anyConnected ||= Boolean(data.connected);
    symbolGrid.append(renderSymbol(symbol, data));
  }
  connectionBadge.textContent = anyConnected ? "CONNECTED" : "STALE";
  connectionBadge.className = anyConnected ? "badge good" : "badge warning";
  $("connectionNotice").classList.toggle("hidden", anyConnected);
  renderCommands(payload.recent_commands || []);
}

async function refresh() {
  if (!state.token || state.busy || state.refreshing || state.mutating || state.pointerDown || document.hidden) return;
  const generation = state.generation;
  state.refreshing = true;
  try {
    const payload = await api("/api/v1/status");
    if (generation === state.generation && !state.pointerDown) renderStatus(payload);
  }
  catch (error) {
    if (generation === state.generation && error.message !== "unauthorized") {
      connectionBadge.textContent = "ERROR";
      connectionBadge.className = "badge bad";
      $("connectionNotice").classList.remove("hidden");
      state.status = null;
    }
  } finally { state.refreshing = false; }
}

async function directPost(path) {
  try { await api(path, { method: "POST" }); await refresh(); }
  catch (error) { showToast(error.message, true); }
}

async function queueCommand(path, body, prefix, key = null) {
  try {
    const command = await mutation(path, body, prefix, key);
    showToast(`${command.symbol} ${command.action} queued`);
    watchCommand(command.command_id);
    return command;
  } catch (error) {
    showToast(error.message, true);
    throw error;
  }
}

async function watchCommand(commandId) {
  const started = Date.now();
  while (Date.now() - started < 25000 && state.token) {
    await new Promise((resolve) => setTimeout(resolve, 250));
    try {
      const command = await api(`/api/v1/commands/${encodeURIComponent(commandId)}`);
      if (["succeeded", "failed", "expired", "uncertain"].includes(command.status)) {
        if (command.status === "succeeded" && command.result?.ok !== false) showToast(`${command.symbol} ${command.action} completed`);
        else if (command.status === "uncertain") showToast(`${command.symbol} ${command.action}: broker outcome uncertain — verify live state before retrying`, true);
        else showToast(`${command.symbol} ${command.action}: ${command.error || command.result?.error || command.status}`, true);
        await refresh();
        return;
      }
    } catch { return; }
  }
}

function currentSymbolState(symbol) { return state.status?.symbols?.[symbol] || null; }

async function submitTrade(side) {
  if (state.busy || state.mutating) return;
  const symbol = $("tradeSymbol").value;
  const orderType = $("orderType").value;
  const riskPct = Number($("riskPct").value);
  const stopLoss = Number($("stopLoss").value);
  const takeProfit = Number($("takeProfit").value || 0);
  const entryPrice = orderType === "limit" ? Number($("entryPrice").value) : null;
  const live = currentSymbolState(symbol);
  if (!live?.connected) { showToast(`${symbol} broker state is not live`, true); return; }
  if (!Number.isFinite(riskPct) || riskPct <= 0 || !Number.isFinite(stopLoss) || stopLoss <= 0) { showToast("Risk % and stop loss are required", true); return; }
  if (!Number.isFinite(takeProfit) || takeProfit < 0) { showToast("Take profit must be zero or a positive price", true); return; }
  if (orderType === "limit" && (!Number.isFinite(entryPrice) || entryPrice <= 0)) { showToast("Limit entry price is required", true); return; }

  const payload = { symbol, side, order_type: orderType, risk_pct: riskPct, stop_loss: stopLoss, take_profit: takeProfit };
  if (orderType === "limit") payload.entry_price = entryPrice;
  state.busy = true;
  $("buyButton").disabled = $("sellButton").disabled = true;
  try {
    const preview = await api("/api/v1/trade/preview", { method: "POST", body: JSON.stringify(payload) });
    const currency = live.account?.currency || "";
    const previewEntry = orderType === "market" ? (side === "BUY" ? preview.ask : preview.bid) : entryPrice;
    const accepted = confirm(
      `${side} ${symbol} ${orderType.toUpperCase()}\n` +
      `Entry: ${price(previewEntry)}\nSL: ${price(stopLoss)}\nTP: ${takeProfit ? price(takeProfit) : "none"}\n` +
      `Broker volume: ${preview.volume}\nRisk: ${money(preview.risk_cash, currency)}\n` +
      `Projected portfolio risk: ${money(preview.portfolio_risk_cash, currency)}\n` +
      `Equity: ${money(preview.equity, currency)}\nSnapshot: ${preview.snapshot_seq}\n\n` +
      `Confirm now. If broker state moves too far, the server will reject this preview.`
    );
    if (!accepted) return;
    const commandKey = uid(`trade-${symbol.toLowerCase()}`);
    await queueCommand("/api/v1/trade", { ...payload, preview_token: preview.preview_token }, `trade-${symbol.toLowerCase()}`, commandKey);
  } catch (error) {
    showToast(`Trade request: ${error.message}. Check Activity before repeating an unconfirmed order.`, true);
  } finally {
    state.busy = false;
    $("buyButton").disabled = $("sellButton").disabled = false;
    await refresh();
  }
}

$("connectButton").addEventListener("click", connect);
tokenInput.addEventListener("keydown", (event) => { if (event.key === "Enter") connect(); });
$("disconnectButton").addEventListener("click", () => disconnect());
$("refreshButton").addEventListener("click", refresh);
$("buyButton").addEventListener("click", () => submitTrade("BUY"));
$("sellButton").addEventListener("click", () => submitTrade("SELL"));
$("orderType").addEventListener("change", () => $("entryPriceLabel").classList.toggle("hidden", $("orderType").value !== "limit"));
$("panicButton").addEventListener("click", async () => {
  if (!confirm("PANIC will lock all authorised entries and flatten all authorised symbols. Continue?")) return;
  try {
    const payload = await mutation("/api/v1/panic", null, "panic");
    showToast(`Panic queued for ${payload.commands.length} symbol(s)`);
    for (const command of payload.commands) watchCommand(command.command_id);
    await refresh();
  } catch (error) { showToast(`Panic request failed: ${error.message}`, true); }
});

if ("serviceWorker" in navigator) navigator.serviceWorker.register("/service-worker.js").catch(() => {});
document.addEventListener("pointerdown", () => { state.pointerDown = true; });
document.addEventListener("pointerup", () => { state.pointerDown = false; });
document.addEventListener("pointercancel", () => { state.pointerDown = false; });
window.addEventListener("blur", () => { state.pointerDown = false; });
document.addEventListener("visibilitychange", () => { if (!document.hidden) refresh(); });
if (state.token) {
  loginView(true);
  refresh();
  state.timer = setInterval(refresh, 1000);
} else loginView(false);
