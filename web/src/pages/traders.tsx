// "Meet the traders": who they are, what they trade and the path they
// suggest; Follow; and a trader's own page to edit their profile.

import { useState, type ChangeEvent, type FormEvent } from "react";

import { PATH_KINDS, type EditableProfile, type PathItem, type Trader, type TraderCard } from "../api/community";
import { friendlyError } from "../api/http";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { imageProblem, splitList } from "../community/words";
import { ProfileCard, type TraderProfile } from "../ui/sections";
import { ErrorNote, Field, Loading, Notice, Page, useLoad } from "../ui/ui";
import { Gated, SignedImage } from "./community";

/** The Home and list card's shape for a trader. */
export function toProfile(t: TraderCard, bio = ""): TraderProfile {
  return { id: t.id, name: t.name, specialisms: t.specialities, bio: bio || t.headline, following: t.following };
}

/** Follow and unfollow, with the follower count kept in step. */
function useFollow<T extends TraderCard>(setOne: (update: (t: T) => T) => void) {
  const { community } = useApp();
  const [error, setError] = useState<string | null>(null);
  const follow = (t: T, on: boolean) => {
    setError(null);
    community
      .follow(t.id, on)
      .then(() => setOne((x) => (x.id === t.id ? { ...x, following: on, followers: Math.max(0, x.followers + (on ? 1 : -1)) } : x)))
      .catch((e: unknown) => setError(friendlyError(e)));
  };
  return { follow, error };
}

function Avatar({ t }: { t: TraderCard }) {
  return t.avatar_url ? <SignedImage path={t.avatar_url} alt={`${t.name}'s picture`} className="avatar-large" /> : null;
}

function List() {
  const { community, provider } = useApp();
  const [loaded] = useLoad(() => community.traders(), [community]);
  const [traders, setTraders] = useState<TraderCard[] | null>(null);
  const list = traders ?? (loaded.state === "ready" ? loaded.value : null);
  const { follow, error } = useFollow<TraderCard>((update) => setTraders((old) => (old ?? list ?? []).map(update)));
  return (
    <Page title="Traders" intro="Who they are, what they trade and the path they suggest. Follow one to see the charts they share.">
      {provider && (
        <p>
          <Link to="/traders/me">Edit my trader profile</Link>
        </p>
      )}
      <ErrorNote message={error} />
      {loaded.state === "loading" && <Loading what="the traders" />}
      {loaded.state === "failed" && <ErrorNote message={loaded.message} />}
      {list && list.length === 0 && <p className="muted">No traders are listed yet. Each one appears here with what they trade and the path they suggest.</p>}
      {list && list.length > 0 && (
        <ul className="list">
          {list.map((t) => (
            <li key={t.id}>
              <ProfileCard profile={toProfile(t)} to={`/traders/${t.id}`} onFollow={(on) => follow(t, on)} />
              <p className="muted small">
                {t.followers} {t.followers === 1 ? "follower" : "followers"}
              </p>
            </li>
          ))}
        </ul>
      )}
    </Page>
  );
}

export function TradersPage() {
  return (
    <Gated name="trader_profiles" title="Traders">
      <List />
    </Gated>
  );
}

function Step({ item, index }: { item: PathItem; index: number }) {
  const mark = `${index + 1}.`;
  const kind = { course: "Course", lesson: "Lesson", link: "Link", note: "Note" }[item.kind];
  return (
    <li className="path-step">
      <span className="path-mark" aria-hidden="true">
        {mark}
      </span>
      <span>
        <span className="muted small">{kind} · </span>
        {item.kind === "link" && item.url ? (
          <a href={item.url} rel="noopener noreferrer" target="_blank">
            {item.title || item.url}
          </a>
        ) : (
          item.title
        )}
        {item.note && <span className="muted small"> — {item.note}</span>}
      </span>
    </li>
  );
}

function Profile({ id }: { id: number }) {
  const { community } = useApp();
  const [loaded] = useLoad(() => community.trader(id), [community, id]);
  const [trader, setTrader] = useState<Trader | null>(null);
  const t = trader ?? (loaded.state === "ready" ? loaded.value : null);
  const { follow, error } = useFollow<Trader>((update) => t && setTrader(update(t)));
  if (loaded.state === "loading") return <Loading what="this trader" />;
  if (loaded.state === "failed" || !t)
    return (
      <Page title="Trader">
        <ErrorNote message={loaded.state === "failed" ? loaded.message : null} />
        <Link to="/traders">All traders</Link>
      </Page>
    );
  return (
    <Page title={t.name} intro={t.headline || undefined}>
      <p>
        <Link to="/traders">All traders</Link>
      </p>
      <div className="profile-hero">
        <Avatar t={t} />
        <div>
          {t.specialities.length > 0 && <p className="small">{t.specialities.join(" · ")}</p>}
          <p className="muted small">
            {t.followers} {t.followers === 1 ? "follower" : "followers"}
          </p>
          <button type="button" aria-pressed={t.following} className={t.following ? undefined : "primary"} onClick={() => follow(t, !t.following)}>
            {t.following ? "✓ Following" : "Follow"}
          </button>
        </div>
      </div>
      <ErrorNote message={error} />
      {t.bio ? <p className="note-text">{t.bio}</p> : <p className="muted small">No bio yet.</p>}
      {t.learning_notes && (
        <section className="card" aria-label="Learning notes">
          <h2 className="card-title">Learning notes</h2>
          <p className="note-text">{t.learning_notes}</p>
        </section>
      )}
      <section className="card" aria-label="Learning path">
        <h2 className="card-title">Learning path</h2>
        {t.path.length === 0 ? (
          <p className="muted small">{t.name} has not set out a path yet.</p>
        ) : (
          <ol className="path">
            {t.path.map((item, i) => (
              <Step key={i} item={item} index={i} />
            ))}
          </ol>
        )}
      </section>
    </Page>
  );
}

export function TraderPage({ id }: { id: number }) {
  return (
    <Gated name="trader_profiles" title="Trader">
      <Profile id={id} />
    </Gated>
  );
}

// ---- a trader's own profile -------------------------------------------------------------

const EMPTY_STEP: PathItem = { kind: "lesson", title: "", url: "", course_id: "", note: "" };

function Editor({ initial }: { initial: EditableProfile }) {
  const { community } = useApp();
  const [profile, setProfile] = useState(initial);
  const [headline, setHeadline] = useState(initial.headline);
  const [bio, setBio] = useState(initial.bio);
  const [specialities, setSpecialities] = useState(initial.specialities.join(", "));
  const [notes, setNotes] = useState(initial.learning_notes);
  const [path, setPath] = useState<PathItem[]>(initial.path);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);

  const setStep = (i: number, patch: Partial<PathItem>) => setPath((p) => p.map((s, j) => (j === i ? { ...s, ...patch } : s)));
  const move = (i: number, by: number) =>
    setPath((p) => {
      const j = i + by;
      if (j < 0 || j >= p.length) return p;
      const next = [...p];
      const [s] = next.splice(i, 1);
      if (s) next.splice(j, 0, s);
      return next;
    });

  const save = (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    setSaved(null);
    community
      .saveProfile({ headline: headline.trim(), bio, specialities: splitList(specialities), learning_notes: notes, path: path.filter((s) => s.title.trim() || s.url.trim()) })
      .then((p) => {
        setProfile(p);
        setPath(p.path);
        setSaved(p.listed ? "Saved. Members see the change now." : "Saved. Members see it once staff list you as a trader.");
      })
      .catch((err: unknown) => setError(friendlyError(err)))
      .finally(() => setBusy(false));
  };

  const avatar = (ev: ChangeEvent<HTMLInputElement>) => {
    const file = ev.target.files?.[0];
    ev.target.value = "";
    if (!file) return;
    const problem = imageProblem(file, 0, 512 * 1024, "512 KB");
    if (problem) return setError(problem);
    setBusy(true);
    setError(null);
    community
      .setAvatar(file)
      .then(() => community.myProfile())
      .then((p) => {
        setProfile(p);
        setSaved("Picture saved.");
      })
      .catch((err: unknown) => setError(friendlyError(err)))
      .finally(() => setBusy(false));
  };

  const removeAvatar = () => {
    setBusy(true);
    setError(null);
    community
      .removeAvatar()
      .then(() => setProfile((p) => ({ ...p, avatar_url: null })))
      .catch((err: unknown) => setError(friendlyError(err)))
      .finally(() => setBusy(false));
  };

  return (
    <Page title="My trader profile" intro="What members see when they meet you: a headline, your story, what you trade and the path you suggest.">
      <p>
        <Link to={`/traders/${profile.id}`}>See it as members do</Link>
      </p>
      {!profile.listed && <Notice>Members do not see your profile yet. It appears once staff list you as a trader.</Notice>}
      <section className="card" aria-label="Picture">
        <h2 className="card-title">Picture</h2>
        {profile.avatar_url ? <SignedImage path={`${profile.avatar_url}?v=${profile.updated_ms}`} alt="Your picture" className="avatar-large" /> : <p className="muted small">No picture yet. Members see your initials.</p>}
        <div className="row-actions">
          <label className="button">
            {profile.avatar_url ? "Change picture" : "Add a picture"}
            <input type="file" accept="image/png,image/jpeg,image/webp" className="visually-hidden" disabled={busy} onChange={avatar} />
          </label>
          {profile.avatar_url && (
            <button type="button" className="danger-outline" disabled={busy} onClick={removeAvatar}>
              Remove picture
            </button>
          )}
        </div>
      </section>
      <form className="form" onSubmit={save}>
        <Field label="Headline" value={headline} onValue={setHeadline} maxLength={120} hint="One line: Gold scalper, London session." />
        <Field label="What you trade" value={specialities} onValue={setSpecialities} hint="Separate with commas, up to 8: XAU, EMA." />
        <div className="field">
          <label htmlFor="trader-bio">About you</label>
          <textarea id="trader-bio" rows={6} maxLength={4000} value={bio} onChange={(e) => setBio(e.target.value)} />
        </div>
        <div className="field">
          <label htmlFor="trader-notes">Learning notes</label>
          <textarea id="trader-notes" rows={5} maxLength={8000} value={notes} onChange={(e) => setNotes(e.target.value)} />
        </div>
        <fieldset className="choices">
          <legend>Learning path, in order</legend>
          {path.length === 0 && <p className="muted small">No steps yet. Add the courses, lessons and links you suggest, in the order to take them.</p>}
          <ol className="list">
            {path.map((s, i) => (
              <li key={i} className="card stack" aria-label={`Step ${i + 1}`}>
                <label className="inline-field">
                  <span>Step {i + 1}</span>
                  <select value={s.kind} onChange={(e) => setStep(i, { kind: PATH_KINDS.find((k) => k === e.target.value) ?? "note" })}>
                    {PATH_KINDS.map((k) => (
                      <option key={k} value={k}>
                        {k.charAt(0).toUpperCase() + k.slice(1)}
                      </option>
                    ))}
                  </select>
                </label>
                <Field label="Title" value={s.title} onValue={(v) => setStep(i, { title: v })} />
                {s.kind === "link" && <Field label="Link (https://)" type="url" value={s.url} onValue={(v) => setStep(i, { url: v })} />}
                <Field label="Note" value={s.note} onValue={(v) => setStep(i, { note: v })} />
                <div className="row-actions">
                  <button type="button" disabled={i === 0} onClick={() => move(i, -1)}>
                    Move up
                  </button>
                  <button type="button" disabled={i === path.length - 1} onClick={() => move(i, 1)}>
                    Move down
                  </button>
                  <button type="button" className="danger-outline" onClick={() => setPath((p) => p.filter((_, j) => j !== i))}>
                    Remove step
                  </button>
                </div>
              </li>
            ))}
          </ol>
          {path.length < 30 && (
            <button type="button" onClick={() => setPath((p) => [...p, { ...EMPTY_STEP }])}>
              Add a step
            </button>
          )}
        </fieldset>
        <ErrorNote message={error} />
        {saved && <Notice>{saved}</Notice>}
        <button type="submit" className="primary" disabled={busy}>
          {busy ? "Saving…" : "Save my profile"}
        </button>
      </form>
    </Page>
  );
}

function Mine() {
  const { community, provider } = useApp();
  const [loaded] = useLoad(() => community.myProfile(), [community]);
  if (!provider)
    return (
      <Page title="My trader profile">
        <p>Only traders have a profile. Staff at the brand list the traders.</p>
      </Page>
    );
  if (loaded.state === "loading") return <Loading what="your profile" />;
  if (loaded.state === "failed")
    return (
      <Page title="My trader profile">
        <ErrorNote message={loaded.message} />
      </Page>
    );
  return <Editor initial={loaded.value} />;
}

export function MyProfilePage() {
  return (
    <Gated name="trader_profiles" title="My trader profile">
      <Mine />
    </Gated>
  );
}
