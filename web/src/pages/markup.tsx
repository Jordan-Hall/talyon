import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  Markup,
  type SharedChart,
  type SharedDrawing,
  type Script,
  type ScriptInputs,
} from "../api/markup";
import { HubError, Problem } from "../api/http";
import { useApp } from "../app/context";
import {
  ErrorNote,
  Field,
  Loading,
  Notice,
  Page,
  useLoad,
  useSubmit,
} from "../ui/ui";
import { usePath } from "../app/router";
import { DEFAULT_MARKET } from "../trading/markets";

const TIMEFRAMES = ["M1", "M5", "M15", "M30", "H1", "H4", "D1"];
export function SharedChartsPage() {
  const { hub, user } = useApp();
  const [authScope, setAuthScope] = useState(hub.session.reviewContext);
  useEffect(() => {
    setAuthScope(hub.session.reviewContext);
    return hub.session.subscribe(() => setAuthScope(hub.session.reviewContext));
  }, [hub]);
  const api = useMemo(() => new Markup(hub), [hub, authScope]);
  const [charts, reload] = useLoad(() => api.charts(), [api], true);
  const [providers, reloadProviders] = useLoad(() => api.providers(), [api], true);
  const [symbol, setSymbol] = useState(DEFAULT_MARKET);
  const [timeframe, setTimeframe] = useState("M15");
  const [visibility, setVisibility] =
    useState<SharedChart["visibility"]>("private");
  const [live, setLive] = useState(false);
  const [selected, setSelected] = useState<SharedChart | null>(null);
  useEffect(() => { setSelected(null); }, [api]);
  const [chartQuery, setChartQuery] = useState("");
  const [chartScope, setChartScope] = useState<"all" | "mine" | "copied">("all");
  const query = chartQuery.trim().toLocaleLowerCase();
  const visibleCharts = charts.state === "ready" ? charts.value.filter(c =>
    (chartScope === "all" || (chartScope === "mine" ? c.owner.id === user?.id : c.copying && c.owner.id !== user?.id)) &&
    (!query || `${c.symbol} ${c.timeframe} ${c.owner.name}`.toLocaleLowerCase().includes(query))) : [];
  const [liveRevision, setLiveRevision] = useState(0);
  useEffect(() => {
    let stop = () => {};
    const refresh = () => { reload(); reloadProviders(); setLiveRevision(value => value + 1); };
    const connect = () => {
      stop();
      if (document.visibilityState === 'hidden') return;
      refresh();
      stop = api.watchMarkups(refresh);
    };
    connect();
    const timer = setInterval(() => { if (document.visibilityState !== 'hidden') refresh(); }, 15000);
    document.addEventListener('visibilitychange', connect);
    return () => { stop(); clearInterval(timer); document.removeEventListener('visibilitychange', connect); };
  }, [api, reload, reloadProviders]);
  const create = useSubmit(async () => {
    if (hub.session.reviewContext !== authScope) throw new Problem('Your session changed. Refresh the shared library.');
    const result = await api.createChart({
      symbol: symbol.trim().toUpperCase(),
      timeframe,
      visibility,
      live,
    });
    if (hub.session.reviewContext !== authScope) return;
    setSelected(result.chart);
    reload();
  });
  return (
    <Page
      title="Shared charts"
      intro="Share chart drawings with your brand or followers. Broker positions and account balances stay private."
    >
      <div className="library-layout">
        <div>
          {charts.state === "ready" && charts.value.length === 0 && (
            <div className="card library-empty">
              <h2>Your shared workspace</h2>
              <p className="muted">
                Create your first chart to save levels, follow a trader or share
                a setup with your members.
              </p>
            </div>
          )}
          {providers.state === "ready" && providers.value.length > 0 && (
            <section className="card">
              <h2>Traders to follow</h2>
              {providers.value.map((p) => (
                <div key={p.id} className="row-actions">
                  <span>
                    {p.name} · {p.charts} shared charts
                  </span>
                  <FollowButton
                    api={api}
                    id={p.id}
                    following={p.following}
                    reload={() => { reloadProviders(); reload(); setLiveRevision(value => value + 1); }}
                  />
                </div>
              ))}
            </section>
          )}
          {providers.state === "failed" && (
            <ErrorNote message={providers.message} />
          )}
          {charts.state === "loading" && <Loading what="shared charts" />}
          {charts.state === "failed" && (
            <>
              <ErrorNote message={charts.message} />
              <button onClick={reload}>Try again</button>
            </>
          )}
          {charts.state === "ready" && (
            <section className="card">
              <Field label="Search shared charts" value={chartQuery} onValue={setChartQuery} placeholder="Provider, market or timeframe" />
              <div className="row-actions" role="group" aria-label="Chart views">
                <button aria-pressed={chartScope === "all"} onClick={() => setChartScope("all")}>Discover</button>
                <button aria-pressed={chartScope === "mine"} onClick={() => setChartScope("mine")}>My charts</button>
                <button aria-pressed={chartScope === "copied"} onClick={() => setChartScope("copied")}>Copied</button>
              </div>
              <p className="muted">{visibleCharts.length} of {charts.value.length} charts</p>
            </section>
          )}
          {charts.state === "ready" && charts.value.length > 0 && visibleCharts.length === 0 && (
            <p className="muted">No charts match this view. Try another search or choose Discover.</p>
          )}
          {charts.state === "ready" && (
            <ul className="list">
              {visibleCharts.map((c) => (
                <li key={c.id} className="card">
                  <button onClick={() => setSelected(c)}>
                    {c.symbol} · {c.timeframe} · {c.owner.name}
                  </button>
                  <p>
                    {c.visibility} · {c.live ? "Live changes" : "Saved markup"}{" "}
                    · Version {c.version}
                  </p>
                </li>
              ))}
            </ul>
          )}
          {selected && (
            <SharedChartEditor
              key={selected.id}
              api={api}
              chart={selected}
              liveRevision={liveRevision}
              onChanged={reload}
              onClose={() => setSelected(null)}
            />
          )}
        </div>
        <form className="form card" onSubmit={create.submit}>
          <h2>Create a chart</h2>
          <Field label="Symbol" required value={symbol} onValue={setSymbol} />
          <label>
            Timeframe
            <select
              value={timeframe}
              onChange={(e) => setTimeframe(e.target.value)}
            >
              {TIMEFRAMES.map((t) => (
                <option key={t}>{t}</option>
              ))}
            </select>
          </label>
          <Visibility value={visibility} onValue={setVisibility} />
          <label className="choice">
            <input
              type="checkbox"
              checked={live}
              onChange={(e) => setLive(e.target.checked)}
            />
            Stream changes live
          </label>
          <ErrorNote message={create.error} />
          <button className="primary" disabled={create.busy}>
            Create chart
          </button>
        </form>
      </div>
    </Page>
  );
}
function Visibility({
  value,
  onValue,
}: {
  value: SharedChart["visibility"];
  onValue: (v: SharedChart["visibility"]) => void;
}) {
  return (
    <label>
      Visible to
      <select
        value={value}
        onChange={(e) =>
          onValue(
            e.target.value === "brand"
              ? "brand"
              : e.target.value === "followers"
                ? "followers"
                : "private",
          )
        }
      >
        <option value="private">Only me</option>
        <option value="brand">Brand members</option>
        <option value="followers">My followers</option>
      </select>
    </label>
  );
}
function FollowButton({
  api,
  id,
  following,
  reload,
}: {
  api: Markup;
  id: number;
  following: boolean;
  reload: () => void;
}) {
  const {hub} = useApp();
  const scope = useRef(hub.session.reviewContext);
  const alive = useRef(true);
  useLayoutEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);
  const action = useSubmit(async () => {
    if (hub.session.reviewContext !== scope.current) throw new Problem('Your session changed. Refresh the shared library.');
    await api.follow(id, !following);
    if (alive.current && hub.session.reviewContext === scope.current) reload();
  });
  return (
    <>
      <button disabled={action.busy} onClick={() => action.submit()}>
        {following ? "Unfollow" : "Follow"}
      </button>
      <ErrorNote message={action.error} />
    </>
  );
}
function SharedChartEditor({
  api,
  chart,
  onChanged,
  onClose,
  liveRevision,
}: {
  api: Markup;
  chart: SharedChart;
  onChanged: () => void;
  onClose: () => void;
  liveRevision: number;
}) {
  const { user } = useApp();
  const [detail, reload] = useLoad(() => api.chart(chart.id), [api, chart.id], true);
  const seenRevision = useRef(liveRevision);
  useEffect(() => {
    if (seenRevision.current !== liveRevision) { seenRevision.current = liveRevision; reload(); }
  }, [liveRevision, reload]);
  const [deleteVersion, setDeleteVersion] = useState<number | null>(null);
  const mine = (detail.state === 'ready' ? detail.value.chart.owner.id : chart.owner.id) === user?.id;
  const remove = useSubmit(async () => {
    if (deleteVersion === null) return;
    try { await api.deleteChart(chart.id, deleteVersion); }
    catch (error) { if (error instanceof HubError && error.status === 409) { setDeleteVersion(null); reload(); onChanged(); } throw error; }
    onClose();
    onChanged();
  });
  const copy = useSubmit(async () => {
    if (detail.state !== "ready") return;
    try {await api.copyChart(chart.id, !detail.value.copying, detail.value.version);}
    catch (error) {if (error instanceof HubError && error.status === 409) {reload();onChanged();} throw error;}
    reload();
    onChanged();
  });
  return (
    <section className="card">
      <h2>
        {chart.symbol} · {chart.owner.name}
      </h2>
      <button onClick={onClose}>Close chart details</button>
      {detail.state === "failed" && <ErrorNote message={detail.message} />}
      {detail.state === "loading" && <Loading what="chart drawings" />}
      {detail.state === "ready" && (
        <>
          {!mine && (
            <>
              <button disabled={copy.busy} onClick={() => copy.submit()}>
                {detail.value.copying
                  ? "Stop copying markup"
                  : "Copy markup onto my chart"}
              </button>
              <ErrorNote message={copy.error} />
            </>
          )}
          {mine && <SharingSettings api={api} chart={detail.value.chart} onChanged={() => { reload(); onChanged(); }} />}
          <ul className="list">
            {detail.value.drawings.map((d) => (
              <SharedDrawingRow
                key={d.id}
                api={api}
                chart={chart.id}
                drawing={d}
                version={detail.value.version}
                mine={mine}
                reload={reload}
              />
            ))}
          </ul>
          {mine && <DrawingForm api={api} chart={chart} reload={reload} snapshot={{version: detail.value.version, ids: detail.value.drawings.map(drawing => drawing.id)}} />}
        </>
      )}
      {mine && (
        <>
          <button disabled={detail.state !== 'ready'} onClick={() => { if (detail.state === 'ready') setDeleteVersion(detail.value.version); }}>Delete chart…</button>
          {deleteVersion !== null && (
            <>
              <p>Delete this chart and its shared drawings?</p>
              <button disabled={remove.busy} onClick={() => remove.submit()}>
                Confirm deletion
              </button>
              <button onClick={() => setDeleteVersion(null)}>
                Keep chart
              </button>
              <ErrorNote message={remove.error} />
            </>
          )}
        </>
      )}
    </section>
  );
}
function SharingSettings({api, chart, onChanged}: {api: Markup; chart: SharedChart; onChanged: () => void}) {
  const {hub} = useApp();
  const scope = useRef(hub.session.reviewContext);
  const [reviewed, setReviewed] = useState(chart);
  const [visibility, setVisibility] = useState(chart.visibility);
  const [live, setLive] = useState(chart.live);
  const [conflicted, setConflicted] = useState(false);
  const alive = useRef(true);
  useLayoutEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);
  const changed = conflicted || chart.version !== reviewed.version;
  const save = useSubmit(async () => {
    const context = hub.session.reviewContext;
    const current = () => alive.current && context === scope.current && hub.session.reviewContext === context && hub.session.currentUser?.id === reviewed.owner.id;
    if (!current()) throw new Problem('Your session changed. Reopen this chart before changing its sharing settings.');
    if (changed) throw new Problem('Review the latest sharing settings before saving.');
    try {
      const result = await api.updateChart(reviewed.id, {visibility, live, timeframe: reviewed.timeframe}, reviewed.version);
      if (!current()) return;
      setReviewed(result.chart);
      onChanged();
    } catch (error) {
      if (current() && error instanceof HubError && error.status === 409) { setConflicted(true); onChanged(); }
      throw error;
    }
  });
  const reviewLatest = () => {
    setReviewed(chart); setVisibility(chart.visibility); setLive(chart.live); setConflicted(false); save.setError(null);
  };
  return <form className="form" onSubmit={save.submit} aria-label="Chart sharing settings">
    <h3>Sharing</h3>
    <p className="muted">Version {reviewed.version} · Drawings only; your broker account stays private.</p>
    <fieldset className="form" disabled={save.busy} style={{border:0,padding:0,margin:0,minWidth:0}}>
      <Visibility value={visibility} onValue={setVisibility} />
      <label className="choice"><input type="checkbox" checked={live} onChange={event => setLive(event.target.checked)} />Stream changes live</label>
    </fieldset>
    <ErrorNote message={save.error} />
    {changed && <Notice>The chart changed. Your unsaved sharing choices are preserved. Review the latest settings before saving.</Notice>}
    <div className="row-actions">
      <button disabled={save.busy || changed}>Save sharing settings</button>
      {changed && <button type="button" disabled={save.busy || (conflicted && chart.version <= reviewed.version)} onClick={reviewLatest}>Review latest sharing settings</button>}
    </div>
  </form>;
}
function SharedDrawingRow({
  api,
  chart,
  drawing,
  version,
  mine,
  reload,
}: {
  api: Markup;
  chart: number;
  drawing: SharedDrawing;
  version: number;
  mine: boolean;
  reload: () => void;
}) {
  const [editVersion, setEditVersion] = useState<number | null>(null);
  const [removeVersion, setRemoveVersion] = useState<number | null>(null);
  const remove = useSubmit(async () => {
    if (removeVersion === null) return;
    try { await api.deleteDrawing(chart, drawing.id, removeVersion); }
    catch (error) { if (error instanceof HubError && error.status === 409) { setRemoveVersion(null); reload(); } throw error; }
    setRemoveVersion(null);
    reload();
  });
  return (
    <li>
      <p>
        {drawing.shape.replaceAll("_", " ")} · {drawing.text} ·{" "}
        {drawing.points
          .map((p) => `${new Date(p[0] * 1000).toLocaleString()} at ${p[1]}`)
          .join(" to ")}
        {drawing.estimated && " · Estimated from image"}
      </p>
      {mine && (
        <button onClick={() => setEditVersion(value => value === null ? version : null)}>
          {editVersion !== null ? "Close drawing editor" : "Edit drawing"}
        </button>
      )}
      {mine && editVersion !== null && <DrawingForm api={api} chart={{ id: chart, timeframe: drawing.timeframe }} drawing={drawing} reload={reload} snapshot={{version: editVersion, ids: [drawing.id]}} />}
      {mine && (
        <button disabled={remove.busy} onClick={() => setRemoveVersion(version)}>
          Remove drawing
        </button>
      )}
      {mine && removeVersion !== null && (
        <div className="card">
          <p>Remove {drawing.text || drawing.shape.replaceAll("_", " ")} from this shared chart? Followers and copied charts will receive the removal.</p>
          <div className="row-actions">
            <button disabled={remove.busy} onClick={() => remove.submit()}>Confirm removal</button>
            <button disabled={remove.busy} onClick={() => setRemoveVersion(null)}>Keep drawing</button>
          </div>
        </div>
      )}
      <ErrorNote message={remove.error} />
    </li>
  );
}
function DrawingForm({
  api,
  chart,
  reload,
  drawing,
  snapshot,
}: {
  api: Markup;
  chart: Pick<SharedChart, "id" | "timeframe">;
  reload: () => void;
  drawing?: SharedDrawing;
  snapshot?: {version: number; ids: readonly string[]};
}) {
  const localTime = (seconds: number | undefined) => {
    if (seconds === undefined) return "";
    const date = new Date(seconds * 1000);
    if (!Number.isFinite(date.getTime())) return "";
    return new Date(date.getTime() - date.getTimezoneOffset() * 60000).toISOString().slice(0, 19);
  };
  const [shape, setShape] = useState<SharedDrawing["shape"]>(drawing?.shape ?? "hline");
  const [time1, setTime1] = useState(() => localTime(drawing?.points[0]?.[0]));
  const [price1, setPrice1] = useState(() => drawing?.points[0] ? String(drawing.points[0][1]) : "");
  const [time2, setTime2] = useState(() => localTime(drawing?.points[1]?.[0]));
  const [price2, setPrice2] = useState(() => drawing?.points[1] ? String(drawing.points[1][1]) : "");
  const [text, setText] = useState(drawing?.text ?? "");
  const [colour, setColour] = useState(drawing?.colour ?? "#d9a441");
  const [width, setWidth] = useState(String(drawing?.width ?? 1.5));
  const [alert, setAlert] = useState(drawing?.alert ?? false);
  const [drawingTimeframe, setDrawingTimeframe] = useState(drawing?.timeframe ?? chart.timeframe);
  const pendingId = useRef<string | null>(null);
  const reviewedVersion = useRef(snapshot?.version ?? 0);
  const [conflicted, setConflicted] = useState(false);
  const [createdId, setCreatedId] = useState<string | null>(null);
  const [createdVersion, setCreatedVersion] = useState<number | null>(null);
  const removed = createdId !== null && createdVersion !== null && snapshot !== undefined && snapshot.version >= createdVersion && !snapshot.ids.includes(createdId);
  const twoPoints =
    shape === "trend_line" || shape === "ray" || shape === "rect";
  const save = useSubmit(async () => {
    if (conflicted) throw new Problem('The chart changed. Close this editor and review the latest chart before saving.');
    if (removed) throw new Problem('This drawing was removed from the chart. Start another drawing to continue.');
    const points: [number, number][] = [
      [Math.floor(new Date(time1).getTime() / 1000), Number(price1)],
    ];
    if (twoPoints)
      points.push([
        Math.floor(new Date(time2).getTime() / 1000),
        Number(price2),
      ]);
    if (
      points.some(
        (p) => !Number.isSafeInteger(p[0]) || p[0] < 946684800 || p[0] > 4102444800 || !Number.isFinite(p[1]) || p[1] <= 0 || p[1] >= 1e9,
      )
    )
      throw new Problem(
        "Use dates between 2000 and 2100 and prices above zero and below 1e9.",
      );
    const lineWidth = Number(width);
    if ([...text].length > 200 || /[\u0000-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/u.test(text)) throw new Problem('Use a plain label of at most 200 characters.');
    if (!Number.isFinite(lineWidth) || lineWidth < 0.5 || lineWidth > 10)
      throw new Problem("Line width must be between 0.5 and 10.");
    const drawingId = drawing?.id ?? pendingId.current ?? crypto.randomUUID();
    if (!drawing) pendingId.current = drawingId;
    let confirmed;
    try { confirmed = await api.drawing(chart.id, drawingId, {
      shape,
      points,
      text,
      colour,
      width: lineWidth,
      alert: shape === "rect" || shape === "text" ? false : alert,
      timeframe: drawingTimeframe,
    }, reviewedVersion.current); }
    catch (error) { if (error instanceof HubError && error.status === 409) { setConflicted(true); reload(); } throw error; }
    reviewedVersion.current = confirmed.version;
    if (!drawing) { setCreatedId(drawingId); setCreatedVersion(confirmed.version); }
    reload();
  });
  return (
    <form className="form" onSubmit={save.submit}>
      <h3>{drawing ? "Edit shared markup" : "Add shared markup"}</h3>
      <fieldset aria-label="Drawing fields" disabled={save.busy} className="form" style={{border: 0, padding: 0, margin: 0, minWidth: 0}}>
      <label>
        Drawing
        <select
          value={shape}
          onChange={(e) => {
            const v = e.target.value;
            if (
              v === "hline" ||
              v === "hray" ||
              v === "trend_line" ||
              v === "ray" ||
              v === "rect" ||
              v === "text"
            ) {
              setShape(v);
              if (v === 'rect' || v === 'text') setAlert(false);
            }
          }}
        >
          {["hline", "hray", "trend_line", "ray", "rect", "text"].map((v) => (
            <option key={v} value={v}>
              {v.replaceAll("_", " ")}
            </option>
          ))}
        </select>
      </label>
      <Field
        label="First time"
        type="datetime-local"
        step="1"
        required
        value={time1}
        onValue={setTime1}
      />
      <Field
        label="First price"
        type="number"
        step="any"
        required
        value={price1}
        onValue={setPrice1}
      />
      {twoPoints && (
        <>
          <Field
            label="Second time"
            type="datetime-local"
            step="1"
            required
            value={time2}
            onValue={setTime2}
          />
          <Field
            label="Second price"
            type="number"
            step="any"
            required
            value={price2}
            onValue={setPrice2}
          />
        </>
      )}
      <Field label="Label" maxLength={200} value={text} onValue={setText} />
      <Field label="Colour" type="color" value={colour} onValue={setColour} />
      <Field label="Line width" type="number" min="0.5" max="10" step="0.5" required value={width} onValue={setWidth} />
      <label>
        Drawing timeframe
        <select value={drawingTimeframe} disabled={save.busy} onChange={event => setDrawingTimeframe(event.target.value)}>
          <option value="">All frames</option>
          {TIMEFRAMES.map(frame => <option key={frame} value={frame}>{frame}</option>)}
        </select>
      </label>
      <label className="choice">
        <input
          type="checkbox"
          checked={alert}
          disabled={shape === 'rect' || shape === 'text'}
          onChange={(e) => setAlert(e.target.checked)}
        />
        Alert level
      </label>
      {shape === 'rect' || shape === 'text' ? <p className="muted">Alerts are available for line drawings.</p> : null}
      </fieldset>
      <ErrorNote message={save.error} />
      {removed ? <p role="alert">This drawing was removed from the chart. Start another drawing to continue.</p> : null}
      {conflicted ? <p role="alert">The chart changed. Close this editor and review the latest chart before saving.</p> : null}
      <button disabled={save.busy || removed || conflicted}>{drawing ? "Save drawing" : createdId ? 'Save changes' : "Add drawing"}</button>
      {!drawing && (createdId || conflicted) ? <>
        <p className="muted">Further saves update this drawing.</p>
        <button type="button" disabled={save.busy} onClick={() => {
          pendingId.current = null; setCreatedId(null); setCreatedVersion(null); setShape('hline');
          reviewedVersion.current = snapshot?.version ?? 0; setConflicted(false);
          save.setError(null);
          setTime1(''); setTime2(''); setPrice1(''); setPrice2(''); setText('');
          setColour('#d9a441'); setWidth('1.5'); setAlert(false); setDrawingTimeframe(chart.timeframe);
        }}>Start another drawing</button>
      </> : null}
    </form>
  );
}

export function ScriptsPage() {
  const { hub } = useApp();
  const api = useMemo(() => new Markup(hub), [hub]);
  const [scope, setScope] = useState<"all" | "mine" | "installed">("all");
  const [query, setQuery] = useState("");
  const [scripts, reload] = useLoad(
    () => api.scripts(scope, query),
    [api, scope, query],
  );
  const [editing, setEditing] = useState<{
    id: number | null;
    name: string;
    description: string;
    source: string;
    visibility: Script["visibility"];
  } | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  // Opened from the chart: straight to that script's code.
  const asked = Number(new URLSearchParams(usePath().split("?")[1] ?? "").get("edit"));
  useEffect(() => {
    if (!Number.isSafeInteger(asked) || asked <= 0) return;
    let live = true;
    api.script(asked).then(
      (d) => {
        if (!live) return;
        if (!d.script.mine || d.source == null) return setMessage("Only a script's author can edit it.");
        setEditing({ id: d.script.id, name: d.script.name, description: d.script.description, source: d.source, visibility: d.script.visibility });
      },
      () => live && setMessage("That script could not be opened. It may have been deleted."),
    );
    return () => { live = false; };
  }, [api, asked]);
  const editor = useRef<HTMLFormElement>(null);
  const editingId = editing?.id ?? null;
  // The editor is under the list, so it comes into view when a script is opened.
  useEffect(() => { if (editingId !== null) editor.current?.scrollIntoView?.({ block: "start" }); }, [editingId]);
  const save = useSubmit(async () => {
    if (!editing) return;
    const { id, ...body } = editing;
    await api.saveScript(id, body);
    setEditing(null);
    reload();
    setMessage("Script saved and compiled.");
  });
  return (
    <Page
      title="Scripts"
      intro="Create, share and install drawing scripts. Scripts draw on charts and cannot place broker orders."
    >
      {message && <Notice>{message}</Notice>}
      <div className="toolbar">
        <Field
          label="Search scripts"
          maxLength={100}
          value={query}
          onValue={setQuery}
        />
        <label>
          Show
          <select
            value={scope}
            onChange={(e) =>
              setScope(
                e.target.value === "mine"
                  ? "mine"
                  : e.target.value === "installed"
                    ? "installed"
                    : "all",
              )
            }
          >
            <option value="all">Visible scripts</option>
            <option value="mine">My scripts</option>
            <option value="installed">Installed scripts</option>
          </select>
        </label>
        <button
          onClick={() =>
            setEditing({
              id: null,
              name: "",
              description: "",
              source: "",
              visibility: "private",
            })
          }
        >
          New script
        </button>
      </div>
      {scripts.state === "loading" && <Loading what="scripts" />}
      {scripts.state === "failed" && (
        <>
          <ErrorNote message={scripts.message} />
          <button onClick={reload}>Try again</button>
        </>
      )}
      {scripts.state === "ready" &&
        scripts.value.map((s) => (
          <ScriptCard
            key={s.id}
            api={api}
            script={s}
            reload={reload}
            onEdit={setEditing}
          />
        ))}
      {editing && (
        <form ref={editor} className="card form" onSubmit={save.submit}>
          <h2>{editing.id === null ? "New script" : "Edit script"}</h2>
          <Field
            label="Name"
            maxLength={60}
            required
            value={editing.name}
            onValue={(name) => setEditing({ ...editing, name })}
          />
          <Field
            label="Description"
            maxLength={500}
            value={editing.description}
            onValue={(description) => setEditing({ ...editing, description })}
          />
          <label>
            Source
            <textarea
              required
              rows={18}
              spellCheck={false}
              value={editing.source}
              onChange={(e) =>
                setEditing({ ...editing, source: e.target.value })
              }
            />
          </label>
          <label>
            Visibility
            <select
              value={editing.visibility}
              onChange={(e) => {
                const v = e.target.value;
                if (
                  v === "private" ||
                  v === "brand" ||
                  v === "followers" ||
                  v === "public"
                )
                  setEditing({ ...editing, visibility: v });
              }}
            >
              {["private", "followers", "brand", "public"].map((v) => (
                <option key={v}>{v}</option>
              ))}
            </select>
          </label>
          <ErrorNote message={save.error} />
          <button className="primary" disabled={save.busy}>
            Compile and save
          </button>
          <button
            type="button"
            disabled={save.busy}
            onClick={() => setEditing(null)}
          >
            Cancel
          </button>
        </form>
      )}
    </Page>
  );
}
function ScriptCard({
  api,
  script,
  reload,
  onEdit,
}: {
  api: Markup;
  script: Script;
  reload: () => void;
  onEdit: (s: {
    id: number | null;
    name: string;
    description: string;
    source: string;
    visibility: Script["visibility"];
  }) => void;
}) {
  const [detail, setDetail] = useState<Awaited<
    ReturnType<Markup["script"]>
  > | null>(null);
  const [source, setSource] = useState("");
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [inputs, setInputs] = useState<ScriptInputs>({});
  const [inputName, setInputName] = useState("");
  const saveInputs = useSubmit(async () => {
    await api.installScript(script.id, true, inputs);
    reload();
  });
  const read = useSubmit(async () => {
    const d = await api.script(script.id);
    setDetail(d);
    setSource(d.source ?? "");
    setInputs(d.install ?? {});
  });
  const install = useSubmit(async () => {
    await api.installScript(script.id, !script.installed);
    reload();
  });
  const fork = useSubmit(async () => {
    const d = await api.forkScript(script.id);
    onEdit({
      id: d.script.id,
      name: d.script.name,
      description: d.script.description,
      source: d.source ?? "",
      visibility: d.script.visibility,
    });
    reload();
  });
  const remove = useSubmit(async () => {
    await api.deleteScript(script.id);
    reload();
  });
  return (
    <article className="card">
      <h2>{script.name}</h2>
      <p>{script.description}</p>
      <p>
        {script.owner.name} · Version {script.version} · {script.visibility}
      </p>
      <div className="row-actions">
        <button disabled={read.busy} onClick={() => read.submit()}>
          View source and versions
        </button>
        <button disabled={install.busy} onClick={() => install.submit()}>
          {script.installed ? "Uninstall" : "Install on my charts"}
        </button>
        <button disabled={fork.busy} onClick={() => fork.submit()}>
          Make my own copy
        </button>
        {script.mine && (
          <button onClick={() => setConfirmDelete(true)}>Delete…</button>
        )}
      </div>
      <ErrorNote
        message={read.error ?? install.error ?? fork.error ?? remove.error}
      />
      {detail && (
        <>
          <label>
            Version
            <select
              defaultValue={script.version}
              onChange={(e) => {
                void api
                  .scriptVersion(script.id, Number(e.target.value))
                  .then((v) => setSource(v.source))
                  .catch((e) =>
                    read.setError(
                      e instanceof Error
                        ? e.message
                        : "Could not load that version.",
                    ),
                  );
              }}
            >
              {detail.versions.map((v) => (
                <option key={v.version} value={v.version}>
                  {v.version} · {new Date(v.created_ms).toLocaleString()}
                </option>
              ))}
            </select>
          </label>
          <pre className="script-source">{source}</pre>
          {script.mine && (
            <button
              onClick={() =>
                onEdit({
                  id: script.id,
                  name: script.name,
                  description: script.description,
                  source: detail.source ?? "",
                  visibility: script.visibility,
                })
              }
            >
              Edit latest version
            </button>
          )}
        </>
      )}
      {detail && (
        <form className="form" onSubmit={saveInputs.submit}>
          <h3>My script inputs</h3>
          <p>
            Use the input names declared in the source. Unspecified inputs use
            the script defaults.
          </p>
          {Object.entries(inputs).map(([key, value]) => (
            <label key={key}>
              {key}
              {typeof value === "boolean" ? (
                <input
                  type="checkbox"
                  checked={value}
                  onChange={(e) =>
                    setInputs({ ...inputs, [key]: e.target.checked })
                  }
                />
              ) : (
                <input
                  type={typeof value === "number" ? "number" : "text"}
                  value={String(value)}
                  onChange={(e) =>
                    setInputs({
                      ...inputs,
                      [key]:
                        typeof value === "number"
                          ? Number(e.target.value)
                          : e.target.value,
                    })
                  }
                />
              )}
              <button
                type="button"
                onClick={() => {
                  const next = { ...inputs };
                  delete next[key];
                  setInputs(next);
                }}
              >
                Use default
              </button>
            </label>
          ))}
          <Field
            label="Input name"
            maxLength={40}
            value={inputName}
            onValue={setInputName}
          />
          <div className="row-actions">
            {(["Number", "Switch", "Colour"] as const).map((kind) => (
              <button
                type="button"
                key={kind}
                disabled={
                  !inputName.trim() || Object.hasOwn(inputs, inputName.trim())
                }
                onClick={() => {
                  setInputs({
                    ...inputs,
                    [inputName.trim()]:
                      kind === "Number"
                        ? 0
                        : kind === "Switch"
                          ? false
                          : "#d9a441",
                  });
                  setInputName("");
                }}
              >
                Add {kind.toLowerCase()}
              </button>
            ))}
          </div>
          <ErrorNote message={saveInputs.error} />
          <button disabled={saveInputs.busy}>Install with these inputs</button>
        </form>
      )}
      {confirmDelete && (
        <>
          <p>Delete this script? Other members' copies remain.</p>
          <button disabled={remove.busy} onClick={() => remove.submit()}>
            Confirm deletion
          </button>
          <button onClick={() => setConfirmDelete(false)}>Keep script</button>
        </>
      )}
    </article>
  );
}
