import { useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import "./crm.css";
import {BrokerProfileImport} from './profile-import';
import { OrderflowUsageDownload } from "./orderflow-usage";
import { PartnerApplications } from "./partner-applications";
import { TrainingCmsSection } from "./training-cms";
import {
  Admin,
  SWITCH_NAMES,
  permissionList,
  permissionWords,
  visibleCrmSections,
  type AdminUser,
  type Member,
  type Capabilities,
  type CrmSection,
  type BotGroup,
  type LiveAdmin,
  type VenueAdmin,
  type EventAdmin,
  type Attendee,
  type MessageTo,
  type TraderAdmin,
  type Role,
  listedChannels,
  topicOf,
} from "../api/admin";
import { seg } from "../api/http";
import { cutoffMinutes, MAX_REPEATS, repeatStarts } from "../community/calendar";
import { useApp } from "../app/context";
import { navigate } from "../app/router";
import {
  ErrorNote,
  Field,
  Loading,
  Notice,
  Page,
  useLoad,
  useSubmit,
  type Loaded,
} from "../ui/ui";

function Result<T>({
  value,
  children,
}: {
  value: Loaded<T>;
  children: (data: T) => ReactNode;
}) {
  return value.state === "ready" ? (
    children(value.value)
  ) : value.state === "failed" ? (
    <ErrorNote message={value.message} />
  ) : (
    <Loading what="records" />
  );
}
export function Action({
  label,
  run,
  confirm,
  confirmLabel,
  keepLabel = "Cancel",
  success = "Saved.",
  disabled = false,
}: {
  label: string;
  run: () => Promise<unknown>;
  confirm?: string;
  /** The confirming button's text, when "Confirm <label>" would read badly. */
  confirmLabel?: string;
  /** The dismissing button's text. */
  keepLabel?: string;
  success?: string;
  disabled?: boolean;
}) {
  const [done, setDone] = useState(false);
  const [review, setReview] = useState<{message: string; run: () => Promise<unknown>} | null>(null);
  const running = useRef(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!review) return;
    cancel.current?.focus();
    return () => { if (document.visibilityState === "visible") trigger.current?.focus(); };
  }, [review]);
  useEffect(() => {
    const hide = () => { if (document.visibilityState !== 'visible') setReview(null); };
    document.addEventListener('visibilitychange', hide);
    return () => document.removeEventListener('visibilitychange', hide);
  }, []);
  const task = useSubmit(async () => {
    if (running.current) return;
    running.current = true;
    setDone(false);
    try { await (review?.run ?? run)(); setDone(true); setReview(null); }
    finally { running.current = false; }
  });
  useEffect(() => {
    if (done && !review && !task.busy && document.visibilityState === "visible") trigger.current?.focus();
  }, [done, review, task.busy]);
  return (
    <span className="crm-action">
      <button
        ref={trigger}
        type="button"
        disabled={task.busy || disabled}
        onClick={() => { if (running.current || disabled) return; if (confirm) setReview({message: confirm, run}); else task.submit(); }}
      >
        {task.busy ? "Working…" : label}
      </button>
      {review && (
        <div className="crm-confirm" role="dialog" aria-label={label} onKeyDown={event => {
          if (event.key === 'Escape' && !running.current && !task.busy) { event.preventDefault(); setReview(null); }
        }}>
          <p>{review.message}</p>
          <button disabled={task.busy || disabled} onClick={() => { if (!running.current && !disabled) task.submit(); }}>
            {confirmLabel ?? `Confirm ${label.toLowerCase()}`}
          </button>
          <button
            ref={cancel}
            className="crm-secondary"
            disabled={task.busy}
            onClick={() => setReview(null)}
          >
            {keepLabel}
          </button>
        </div>
      )}
      <ErrorNote message={task.error} />
      {done && success && <span role="status"> {success}</span>}
    </span>
  );
}
function Check({
  label,
  checked,
  onChange,
  disabled = false,
}: {
  label: string;
  checked: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
}) {
  return (
    <label>
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        onChange={(e) => onChange(e.target.checked)}
      />{" "}
      {label}
    </label>
  );
}
function Multiline({
  label,
  value,
  onValue,
}: {
  label: string;
  value: string;
  onValue: (value: string) => void;
}) {
  return (
    <label className="field crm-multiline">
      {label}
      <textarea
        rows={4}
        value={value}
        onChange={(e) => onValue(e.target.value)}
      />
    </label>
  );
}
function Select({
  label,
  value,
  onChange,
  options,
}: {
  label: string;
  value: string;
  onChange: (v: string) => void;
  options: readonly string[];
}) {
  return (
    <label>
      {label}
      <select value={value} onChange={(e) => onChange(e.target.value)}>
        {options.map((o) => (
          <option key={o} value={o}>
            {o || "All"}
          </option>
        ))}
      </select>
    </label>
  );
}
function MemberForm({
  admin,
  member,
  done,
}: {
  admin: Admin;
  member?: Member;
  done: () => void;
}) {
  const [name, setName] = useState(member?.name ?? "");
  const [email, setEmail] = useState("");
  const [whatsapp, setWhatsapp] = useState(member?.whatsapp ?? "");
  const [telegram, setTelegram] = useState(member?.telegram ?? "");
  const [accounts, setAccounts] = useState("");
  const [password, setPassword] = useState<string | null>(null);
  const task = useSubmit(async () => {
    const profile = {
      name: name.trim(),
      whatsapp: whatsapp.trim(),
      telegram: telegram.trim(),
    };
    if (member) await admin.updateMember(member.id, profile);
    else {
      const response = await admin.createMember({
        ...profile,
        email: email.trim(),
        accounts: accounts.trim()
          ? accounts.split(/[\s,]+/).map(positiveId)
          : [],
      });
      setPassword(response.temporary_password);
    }
    done();
  });
  return (
    <form onSubmit={task.submit}>
      <Field label="Name" value={name} onValue={setName} required />
      {!member && (
        <Field label="Email" type="email" value={email} onValue={setEmail} />
      )}
      <Field
        label="WhatsApp"
        value={whatsapp}
        onValue={setWhatsapp}
        hint="Full international number"
      />
      <Field label="Telegram username" value={telegram} onValue={setTelegram} />
      {!member && (
        <Field
          label="MT5 account numbers"
          value={accounts}
          onValue={setAccounts}
          hint="Separate account numbers with spaces or commas"
        />
      )}
      <button disabled={task.busy}>Save member</button>
      <ErrorNote message={task.error} />
      {password && (
        <Notice>
          Temporary password: <code>{password}</code>. Give this to the member
          securely. It is only shown here once.
        </Notice>
      )}
    </form>
  );
}
export function positiveId(value: string): number {
  const n = Number(value);
  if (!/^\d+$/.test(value) || !Number.isSafeInteger(n) || n <= 0)
    throw new Error("Enter a positive whole account or user number.");
  return n;
}
function Members({ admin, powers }: { admin: Admin; powers: Capabilities }) {
  const [q, setQ] = useState("");
  const [data, reload] = useLoad(() => admin.members(q), [admin, q]);
  const [picked, setPicked] = useState<Member | null>(null);
  const manage = powers.capabilities.includes("users.manage");
  return (
    <>
      <Field label="Search members" value={q} onValue={setQ} />
      <Result value={data}>
        {(rows) => (
          <>
            {rows.length === 0 && <p>No members match.</p>}
            {rows.map((m) => (
              <article className="card" key={m.id}>
                <h3>{m.name || m.email}</h3>
                <p>
                  {m.email} · {m.member_status} ·{" "}
                  {m.entitled ? "Receives signals" : "No signal access"}
                </p>
                <p>
                  WhatsApp: {m.whatsapp || "Not set"} · Telegram:{" "}
                  {m.telegram || "Not set"} ·{" "}
                  {m.telegram_linked ? "Linked" : "Not linked"}
                </p>
                <p>
                  MT5:{" "}
                  {m.accounts
                    .map((a) => `${a.login}`)
                    .join(", ") || "No accounts"}
                </p>
                {manage && (
                  <>
                    <button onClick={() => setPicked(m)}>Edit member</button>
                    <Action
                      label={
                        m.member_status === "removed"
                          ? "Restore member"
                          : "Remove member"
                      }
                      confirm={
                        m.member_status === "removed"
                          ? "Restore this member's account access?"
                          : "Remove this member's signals and Telegram group access?"
                      }
                      run={async () => {
                        await admin.memberStatus(
                          m.id,
                          m.member_status !== "removed",
                        );
                        reload();
                      }}
                    />
                  </>
                )}
              </article>
            ))}
          </>
        )}
      </Result>
      {manage && (
        <details open={picked !== null}>
          <summary>{picked ? "Edit member" : "Add member"}</summary>
          <MemberForm
            key={picked?.id ?? "new"}
            admin={admin}
            {...(picked ? { member: picked } : {})}
            done={reload}
          />
          {picked && (
            <button onClick={() => setPicked(null)}>Close edit</button>
          )}
        </details>
      )}
    </>
  );
}
function UserDetail({
  admin,
  user,
  powers,
  reload,
}: {
  admin: Admin;
  user: AdminUser;
  powers: Capabilities;
  reload: () => void;
}) {
  const has = (cap: string) => powers.capabilities.includes(cap);
  const [role, setRole] = useState(user.role);
  const [roles] = useLoad(() => admin.roles(), [admin]);
  const [channels] = useLoad(
    () => (has("channels.grant") ? admin.channels() : Promise.resolve([])),
    [admin],
  );
  const [grants, reloadGrants] = useLoad(
    () => admin.grants(user.id),
    [admin, user.id],
  );
  const [devices, reloadDevices] = useLoad(
    () => (has("push.manage") ? admin.devices(user.id) : Promise.resolve([])),
    [admin, user.id],
  );
  const path = `/v1/admin/users/${seg(user.id)}`;
  return (
    <article className="card">
      <h3>{user.name || user.email}</h3>
      <p>
        {user.email} · {user.role_name || user.role} · {user.status}
      </p>
      {has("users.promote") && (
        <Result value={roles}>
          {(rows) => (
            <>
              <Select
                label="Role"
                value={role}
                onChange={setRole}
                options={[
                  user.role,
                  ...rows
                    .filter((r) => r.editable_by_you && r.key !== user.role)
                    .map((r) => r.key),
                ]}
              />
              <Action
                label="Save role"
                confirm={`Change ${user.name || user.email} from ${user.role_name || user.role} to ${role}?`}
                run={async () => {
                  await admin.change(`${path}/role`, { role }, "PUT");
                  reload();
                }}
              />
            </>
          )}
        </Result>
      )}
      {has("channels.grant") && (
        <Result value={channels}>
          {(offers) => (
            <Result value={grants}>
              {(access) => (
                <>
                  {offers.map((o) => (
                    <div key={o.channel_id}>
                      <p>
                        {o.name} ·{" "}
                        {access.entitled_channels.includes(o.channel_id)
                          ? "Receives it"
                          : "Does not receive it"}
                      </p>
                      <Action
                        label={
                          access.grants.find(
                            (g) => g.channel_id === o.channel_id,
                          )?.allow
                            ? "Remove grant"
                            : "Grant channel"
                        }
                        run={async () => {
                          const granted = access.grants.find(
                            (g) => g.channel_id === o.channel_id,
                          )?.allow;
                          await admin.change(
                            `${path}/grants/${seg(o.channel_id)}`,
                            { allow: true },
                            granted ? "DELETE" : "PUT",
                          );
                          reloadGrants();
                        }}
                      />
                      <Action
                        label="Deny channel"
                        confirm="Deny this channel even if the member's verified account would normally receive it?"
                        run={async () => {
                          await admin.change(
                            `${path}/grants/${seg(o.channel_id)}`,
                            { allow: false },
                            "PUT",
                          );
                          reloadGrants();
                        }}
                      />
                    </div>
                  ))}
                </>
              )}
            </Result>
          )}
        </Result>
      )}
      {has("users.manage") && (
        <>
          <Action
            label={user.provider ? "Remove provider status" : "Make provider"}
            run={async () => {
              await admin.change(path, { provider: !user.provider }, "PATCH");
              reload();
            }}
          />
          <Action
            label={user.status === "active" ? "Disable login" : "Enable login"}
            confirm="Change this user's ability to sign in?"
            run={async () => {
              await admin.change(
                path,
                { status: user.status === "active" ? "disabled" : "active" },
                "PATCH",
              );
              reload();
            }}
          />
          <Action
            label="Email password reset"
            run={() => admin.change(`${path}/send-reset`)}
          />
          <Action
            label="Reset two-step sign-in"
            confirm="This disables their authenticator, email codes and recovery codes and signs out every device. Verify the member's identity first."
            run={() => admin.change(`${path}/reset-2fa`)}
          />
          <Action
            label="Download their data (subject access)"
            success="Saved as a JSON file."
            confirm="Download everything held about this user? Verify the request came from them first, and send it to them securely."
            run={async () => saveJsonFile(await admin.userData(user.id), `user-${user.id}-data.json`)}
          />
          <Action
            label="Erase this user"
            success="Erased."
            confirmLabel="Erase this user for good"
            keepLabel="Keep this user"
            confirm="Erases this user's sign-in, name, email and contacts, MT5 account numbers, journal, charts, scripts, event bookings, alerts and trader profile, and removes them from the brand's Telegram groups. This cannot be undone. Kept without their name, because the law requires it: a record that the account was erased (2 years), exchange data-usage records (24 months) and broker commission records (6 years). Backups drop their data within 30 days. Check the request came from them first."
            run={() => admin.eraseUser(user.id)}
          />
        </>
      )}
      {has("sessions.revoke") && (
        <Action
          label="Sign out all devices"
          confirm="End all this user's sign-in sessions?"
          run={() => admin.change(`${path}/sessions/revoke`)}
        />
      )}
      {has("push.manage") && (
        <Result value={devices}>
          {(rows) => (
            <>
              {rows.map((d) => (
                <p key={d.id}>
                  {d.kind} · {new Date(d.created_ms).toLocaleString()}{" "}
                  <Action
                    label="Remove push device"
                    run={async () => {
                      await admin.change(
                        `${path}/devices/${seg(d.id)}`,
                        {},
                        "DELETE",
                      );
                      reloadDevices();
                    }}
                  />
                </p>
              ))}
            </>
          )}
        </Result>
      )}
    </article>
  );
}
/** Hand the browser a JSON file to save. */
function saveJsonFile(value: unknown, name: string) {
  const url = URL.createObjectURL(new Blob([JSON.stringify(value, null, 2)], { type: "application/json" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
function Users({ admin, powers }: { admin: Admin; powers: Capabilities }) {
  const [q, setQ] = useState("");
  const [data, reload] = useLoad(() => admin.users(q), [admin, q]);
  return (
    <>
      <Field label="Search users" value={q} onValue={setQ} />
      {powers.capabilities.includes("users.view") && <OrderflowUsageDownload admin={admin} />}
      {powers.capabilities.includes("users.manage") && (
        <CreateUser admin={admin} powers={powers} reload={reload} />
      )}
      <Result value={data}>
        {(rows) => (
          <>
            {rows.length === 0 && <p>No users match.</p>}
            {rows.map((u) => (
              <details key={u.id}>
                <summary>
                  {u.name || u.email} · {u.role_name || u.role}
                </summary>
                <UserDetail
                  key={`${u.id}-${u.role}-${u.status}-${u.provider}`}
                  admin={admin}
                  user={u}
                  powers={powers}
                  reload={reload}
                />
              </details>
            ))}
          </>
        )}
      </Result>
    </>
  );
}
function CreateUser({
  admin,
  powers,
  reload,
}: {
  admin: Admin;
  powers: Capabilities;
  reload: () => void;
}) {
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [telegram, setTelegram] = useState("");
  const [role, setRole] = useState("customer");
  const [password, setPassword] = useState<string | null>(null);
  const [roles] = useLoad(() => admin.roles(), [admin]);
  const task = useSubmit(async () => {
    const created = await admin.createUser({ name, email, telegram, role });
    setPassword(created.temporary_password);
    reload();
  });
  return (
    <details>
      <summary>Add user</summary>
      <form onSubmit={task.submit}>
        <Field label="User name" value={name} onValue={setName} required />
        <Field
          label="User email"
          type="email"
          value={email}
          onValue={setEmail}
          required
        />
        <Field
          label="Telegram username"
          value={telegram}
          onValue={setTelegram}
        />
        {powers.capabilities.includes("users.promote") && (
          <Result value={roles}>
            {(rows) => (
              <Select
                label="New user role"
                value={role}
                onChange={setRole}
                options={[
                  "customer",
                  ...rows
                    .filter((r) => r.editable_by_you && r.key !== "customer")
                    .map((r) => r.key),
                ]}
              />
            )}
          </Result>
        )}
        <button disabled={task.busy}>Create user</button>
        <ErrorNote message={task.error} />
        {password && (
          <Notice>
            Temporary password: <code>{password}</code>. Give it to the user
            securely.
          </Notice>
        )}
      </form>
    </details>
  );
}
export function ChannelImportOutcome({ imported }: { imported: number }) {
  return (
    <Notice>
      {imported > 0
        ? `${imported} channels imported.`
        : "No channels were imported. Check the desk export for valid channel IDs and dialects."}
    </Notice>
  );
}
export function grantableRoleCapabilities(powers: Capabilities): string[] {
  const platform = [
    "tenants.manage",
    "channels.offer",
    "channels.manage",
    "audit.view_all",
  ];
  return powers.capabilities.filter(
    (cap) => powers.tenant.platform || !platform.includes(cap),
  );
}
export function EditRole({
  admin,
  role,
  powers,
  reload,
}: {
  admin: Admin;
  role: Role;
  powers: Capabilities;
  reload: () => void;
}) {
  const [name, setName] = useState(role.name);
  const [caps, setCaps] = useState(role.capabilities);
  return (
    <details>
      <summary>Edit {role.name}</summary>
      <Field label="Role name" value={name} onValue={setName} />
      {role.key === "customer" && role.builtin && (
        <p>
          The sign-up role always has no staff permissions. Create a custom role
          to grant permissions.
        </p>
      )}
      {grantableRoleCapabilities(powers).map((c) => (
        <div key={c}>
          <Check
            label={permissionWords(c)}
            checked={caps.includes(c)}
            disabled={role.key === "customer" && role.builtin}
            onChange={(on) =>
              setCaps((current) =>
                on ? [...current, c] : current.filter((v) => v !== c),
              )
            }
          />
        </div>
      ))}
      <Action
        label="Save role permissions"
        confirm={`Change ${name || role.name} for every user with this role? Reviewed permissions: ${role.key === 'customer' && role.builtin ? 'none' : caps.map(permissionWords).join(', ') || 'none'}.`}
        run={async () => {
          await admin.change(
            `/v1/admin/roles/${seg(role.key)}`,
            {
              name,
              ...(role.key === "customer" && role.builtin
                ? {}
                : { capabilities: caps }),
            },
            "PATCH",
          );
          reload();
        }}
      />
    </details>
  );
}
function Roles({ admin, powers }: { admin: Admin; powers: Capabilities }) {
  const [data, reload] = useLoad(() => admin.roles(), [admin]);
  const [key, setKey] = useState("");
  const [name, setName] = useState("");
  const [caps, setCaps] = useState<string[]>([]);
  return (
    <>
      <Result value={data}>
        {(rows) => (
          <>
            {rows.map((r) => (
              <article key={r.key}>
                <h3>{r.name}</h3>
                <p>
                  {r.users} users · {permissionList(r.capabilities)}
                </p>
                {r.editable_by_you && (
                  <EditRole
                    key={`${r.key}-${r.name}-${r.capabilities.join()}`}
                    admin={admin}
                    role={r}
                    powers={powers}
                    reload={reload}
                  />
                )}
                {!r.builtin && r.editable_by_you && (
                  <Action
                    label="Delete role"
                    confirm="Delete this unused custom role?"
                    run={async () => {
                      await admin.change(
                        `/v1/admin/roles/${seg(r.key)}`,
                        {},
                        "DELETE",
                      );
                      reload();
                    }}
                  />
                )}
              </article>
            ))}
          </>
        )}
      </Result>
      <h3>Add role</h3>
      <Field label="Short name, for the records" value={key} onValue={setKey} />
      <Field label="Role name" value={name} onValue={setName} />
      {grantableRoleCapabilities(powers).map((c) => (
        <div key={c}>
          <Check
            label={permissionWords(c)}
            checked={caps.includes(c)}
            onChange={(on) =>
              setCaps((current) =>
                on ? [...current, c] : current.filter((v) => v !== c),
              )
            }
          />
        </div>
      ))}
      <Action
        label="Create role"
        run={async () => {
          await admin.change("/v1/admin/roles", {
            key,
            name,
            capabilities: caps,
          });
          reload();
        }}
      />
    </>
  );
}
function Accounts({ admin }: { admin: Admin }) {
  const [data] = useLoad(() => admin.accounts(), [admin]);
  return (
    <Result value={data}>
      {(rows) => (
        <>
          {rows.length === 0 && <p>No accounts yet.</p>}
          {rows.map((a) => (
            <article key={a.id}>
              <h3>
                {a.login} · {a.server}
              </h3>
              <p>
                {a.mode} · User {a.user_id}
              </p>
            </article>
          ))}
        </>
      )}
    </Result>
  );
}
function Channels({ admin, powers }: { admin: Admin; powers: Capabilities }) {
  const [data, reload] = useLoad(() => admin.channels(), [admin]);
  return (
    <Result value={data}>
      {(rows) => (
        <>
          {rows.map((o) => (
            <article key={o.channel_id}>
              <h3>{o.name}</h3>
              <p>
                {o.live ? "Live" : "Off"} · Granted members ·{" "}
                {o.default_symbol}
              </p>
              {powers.capabilities.includes("channels.label") && (
                <ChannelForm
                  admin={admin}
                  id={o.channel_id}
                  label={o.label}
                  reload={reload}
                />
              )}
              {powers.capabilities.includes("channels.trailing") && (
                <TrailingSwitch
                  key={`${o.channel_id}-${o.trailing_allowed}`}
                  admin={admin}
                  id={o.channel_id}
                  name={o.name}
                  allowed={o.trailing_allowed}
                  reload={reload}
                />
              )}
            </article>
          ))}
        </>
      )}
    </Result>
  );
}
export function TrailingSwitch({
  admin,
  id,
  name,
  allowed,
  reload,
}: {
  admin: Admin;
  id: number;
  name: string;
  allowed: boolean;
  reload: () => void;
}) {
  const [on, setOn] = useState(allowed);
  return (
    <>
      <Check label="Allow trailing stops" checked={on} onChange={setOn} />
      <p>Off: members' phones will not trail stops on trades from this channel.</p>
      <Action
        label="Save trailing"
        disabled={on === allowed}
        confirm={on ? `Let members' phones trail stops on trades from ${name}?` : `Stop members' phones trailing stops on trades from ${name}?`}
        run={async () => {
          await admin.change(
            `/v1/admin/channels/${seg(id)}/trailing`,
            { trailing_allowed: on },
            "PUT",
          );
          reload();
        }}
      />
    </>
  );
}
function ChannelForm({
  admin,
  id,
  label,
  reload,
}: {
  admin: Admin;
  id: number;
  label: string;
  reload: () => void;
}) {
  const [name, setName] = useState(label);
  return (
    <>
      <Field label="Channel label" value={name} onValue={setName} />
      <p>Only members granted this channel receive its signals.</p>
      <Action
        label="Save channel"
        confirm={`Save channel ${id} as ${name || 'its existing name'}?`}
        run={async () => {
          await admin.change(
            `/v1/admin/channels/${seg(id)}`,
            { label: name },
            "PUT",
          );
          reload();
        }}
      />
    </>
  );
}
function Branding({
  admin,
  powers,
  reload,
}: {
  admin: Admin;
  powers: Capabilities;
  reload: () => void;
}) {
  const [name, setName] = useState(powers.tenant.name);
  const [accent, setAccent] = useState(powers.tenant.accent);
  const [registration, setRegistration] = useState(powers.tenant.registration);
  const [switches, setSwitches] = useState(powers.tenant.switches);
  const [logo, setLogo] = useState<File | null>(null);
  return (
    <>
      <Field label="Brand name" value={name} onValue={setName} maxLength={80} />
      <Field
        label="Accent colour"
        type="color"
        value={accent || "#d9a441"}
        onValue={setAccent}
      />
      <Select
        label="Registration"
        value={registration}
        onChange={setRegistration}
        options={["open", "closed"]}
      />
      {powers.owner && (
        <fieldset>
          <legend>Brand switches</legend>
          {SWITCH_NAMES.map((s) => (
            <div key={s}>
              <Check
                label={s.replaceAll("_", " ")}
                checked={switches[s]}
                onChange={(on) =>
                  setSwitches((current) => ({ ...current, [s]: on }))
                }
              />
            </div>
          ))}
        </fieldset>
      )}
      <Action
        label="Save branding"
        confirm={`Save ${name} with ${registration} registration${powers.owner ? ` and these enabled brand features: ${SWITCH_NAMES.filter(key => switches[key]).map(key => key.replaceAll('_', ' ')).join(', ') || 'none'}` : ''}?`}
        run={async () => {
          await admin.change(
            "/v1/admin/branding",
            {
              name,
              accent,
              registration,
              ...(powers.owner ? { switches } : {}),
            },
            "PATCH",
          );
          reload();
        }}
      />
      <label>
        Brand logo
        <input
          type="file"
          accept="image/png,image/jpeg,image/webp"
          onChange={(e) => setLogo(e.target.files?.[0] ?? null)}
        />
      </label>
      {logo && <Action label="Upload logo" run={() => admin.logo(logo)} />}
      <p>PNG, JPEG or WebP, up to 256 KB.</p>
    </>
  );
}
function Telegram({ admin }: { admin: Admin }) {
  const [data, reload] = useLoad(() => admin.bot(), [admin]);
  return (
    <Result value={data}>
      {(bot) => (
        <BotForm
          key={bot.version}
          admin={admin}
          username={bot.username}
          original={bot.groups}
          version={bot.version}
          reload={reload}
        />
      )}
    </Result>
  );
}
export function BotForm({
  admin,
  username,
  original,
  version,
  reload,
}: {
  admin: Admin;
  username: string | null;
  original: BotGroup[];
  version: string;
  reload: () => void;
}) {
  const [token, setToken] = useState("");
  const [groups, setGroups] = useState(original);
  const [tokenAction, setTokenAction] = useState<'preserve' | 'change' | 'clear'>('preserve');
  const [blocked, setBlocked] = useState(false);
  const reviewedGroups = tokenAction === 'clear' ? [] : groups;
  return (
    <>
      <p>Bot: {username ? `@${username}` : "Not configured"}</p>
      <label>Bot token action
        <select value={tokenAction} disabled={blocked} onChange={event => {
          const value = event.target.value;
          if (value === 'preserve' || value === 'change' || value === 'clear') { setTokenAction(value); setToken(''); }
        }}>
          <option value="preserve">Keep existing token</option>
          <option value="change">Replace token</option>
          <option value="clear">Clear bot and all groups</option>
        </select>
      </label>
      {tokenAction === 'change' && <Field
        label="Bot token"
        type="password"
        autoComplete="off"
        value={token}
        onValue={setToken}
        hint="The token is kept private and excluded from the review."
      />}
      {tokenAction === 'clear' && <Notice>This removes the bot token and every configured signal group.</Notice>}
      {tokenAction !== 'clear' && groups.map((g, i) => (
        <fieldset key={i}>
          <legend>Signal group {i + 1}</legend>
          <Field
            label="Chat ID"
            value={String(g.chat_id)}
            onValue={(v) =>
              setGroups(
                groups.map((row, index) =>
                  index === i ? { ...row, chat_id: v } : row,
                ),
              )
            }
          />
          <Field
            label="Group title"
            value={g.title}
            onValue={(v) =>
              setGroups(
                groups.map((row, index) =>
                  index === i ? { ...row, title: v } : row,
                ),
              )
            }
          />
          <Field
            label="Invite link"
            value={g.invite_link}
            onValue={(v) =>
              setGroups(
                groups.map((row, index) =>
                  index === i ? { ...row, invite_link: v } : row,
                ),
              )
            }
          />
          <button
            onClick={() => setGroups(groups.filter((_, index) => index !== i))}
          >
            Remove group
          </button>
        </fieldset>
      ))}
      {tokenAction !== 'clear' && <button
        disabled={blocked || groups.length >= 100}
        onClick={() =>
          setGroups([...groups, { chat_id: '', title: "", invite_link: "" }])
        }
      >
        Add group
      </button>}
      <Action
        label="Save bot"
        disabled={blocked}
        confirm={`Save reviewed bot settings at version ${version}? Token action: ${tokenAction}. Groups: ${reviewedGroups.map(group => `${group.title || 'Untitled'} (${group.chat_id}), invite ${group.invite_link || 'none'}`).join('; ') || 'none'}.`}
        run={async () => {
          try {
            await admin.saveBot(reviewedGroups, tokenAction === 'change' ? { token_action: 'change', bot_token: token } : { token_action: tokenAction }, version);
            setToken(''); reload();
          } catch (error) {
            setToken(''); setBlocked(true); throw error;
          }
        }}
      />
      {blocked && <Notice>Refresh bot settings and review them again before saving.</Notice>}
      <button className="crm-secondary" onClick={reload}>Refresh bot settings</button>
    </>
  );
}
function Audit({
  admin,
  platform = false,
}: {
  admin: Admin;
  platform?: boolean;
}) {
  const [before, setBefore] = useState<number | undefined>();
  const [data] = useLoad(
    () => (platform ? admin.platformAudit(before) : admin.audit(before)),
    [admin, before, platform],
  );
  return (
    <>
      <button onClick={() => setBefore(undefined)}>Newest</button>
      <Result value={data}>
        {(rows) => (
          <>
            {rows.map((a) => (
              <p key={a.id}>
                {new Date(a.at_ms).toLocaleString()} ·{" "}
                {a.actor === null ? "System" : `User ${a.actor}`} · {a.action} ·{" "}
                {a.target} {platform ? `· ${a.tenant_id}` : ""}
              </p>
            ))}
            {rows.length === 100 && (
              <button onClick={() => setBefore(rows[rows.length - 1]?.id)}>
                Older entries
              </button>
            )}
          </>
        )}
      </Result>
    </>
  );
}
function Brands({ admin }: { admin: Admin }) {
  const [data, reload] = useLoad(() => admin.tenants(), [admin]);
  const [id, setId] = useState("");
  const [name, setName] = useState("");
  const [accent, setAccent] = useState("#d9a441");
  return (
    <>
      <Result value={data}>
        {(rows) => (
          <>
            {rows.map(({ tenant: t, channels }) => (
              <article key={t.id}>
                <h3>
                  {t.name} · {t.id}
                </h3>
                <BrandOwnerForm admin={admin} tenant={t.id} />
                <BrandDomainsPanel admin={admin} tenant={t.id} />
                <p>
                  {t.status} ·{" "}
                  {channels.map((c) => c.name).join(", ") || "No channels"}
                </p>
                {!t.platform && (
                  <Action
                    label={
                      t.status === "active" ? "Suspend brand" : "Activate brand"
                    }
                    confirm="Change whether every member of this brand can sign in and receive signals?"
                    run={async () => {
                      await admin.change(
                        `/v1/platform/tenants/${seg(t.id)}`,
                        {
                          status:
                            t.status === "active" ? "suspended" : "active",
                        },
                        "PATCH",
                      );
                      reload();
                    }}
                  />
                )}
              </article>
            ))}
          </>
        )}
      </Result>
      <h3>Create brand</h3>
      <Field label="Brand ID" value={id} onValue={setId} />
      <Field label="Brand name" value={name} onValue={setName} />
      <Field
        label="Accent colour"
        type="color"
        value={accent}
        onValue={setAccent}
      />
      <Action
        label="Create brand"
        run={async () => {
          await admin.createTenant({ id, name, accent });
          reload();
        }}
      />
    </>
  );
}
function BrandOwnerForm({ admin, tenant }: { admin: Admin; tenant: string }) {
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState<string | null>(null);
  const task = useSubmit(async () => {
    const response = await admin.createBrandUser(tenant, {
      name,
      email,
      role: "owner",
    });
    setPassword(response.temporary_password);
  });
  return (
    <details>
      <summary>Add brand owner</summary>
      <form onSubmit={task.submit}>
        <Field label="Owner name" value={name} onValue={setName} required />
        <Field
          label="Owner email"
          type="email"
          value={email}
          onValue={setEmail}
          required
        />
        <button disabled={task.busy}>Create owner</button>
        <ErrorNote message={task.error} />
        {password && (
          <Notice>
            Temporary password: <code>{password}</code>. Give it to the owner
            securely.
          </Notice>
        )}
      </form>
    </details>
  );
}
function BrandDomainsPanel({ admin, tenant }: { admin: Admin; tenant: string }) {
  const [open, setOpen] = useState(false);
  const [host, setHost] = useState("");
  const [note, setNote] = useState("");
  const [data, reload] = useLoad(
    () => (open ? admin.tenantDomains(tenant) : Promise.resolve(null)),
    [admin, tenant, open],
  );
  const add = useSubmit(async () => {
    const clean = host.trim().toLowerCase();
    if (!clean) return;
    setNote("");
    await admin.addTenantDomain(tenant, clean);
    setHost("");
    reload();
  });
  return (
    <details
      onToggle={(e) => setOpen((e.currentTarget as HTMLDetailsElement).open)}
    >
      <summary>Custom CNAME domains</summary>
      {open && (
        <Result value={data}>
          {(info) =>
            info ? (
              <div>
                {info.cname_target && (
                  <p className="muted small">
                    Point a DNS <code>CNAME</code> record to{" "}
                    <code>{info.cname_target}</code>, then add and verify the
                    domain below.
                  </p>
                )}
                {info.config_domains.length > 0 && (
                  <p className="muted small">
                    Config domains: {info.config_domains.join(", ")}
                  </p>
                )}
                {info.domains.length === 0 ? (
                  <p className="muted small">No custom CNAME domains attached yet.</p>
                ) : (
                  <ul>
                    {info.domains.map((d) => (
                      <li key={d.host}>
                        <code>{d.host}</code> ·{" "}
                        {d.verified_ms ? "Verified" : "Pending DNS"}{" "}
                        <button
                          type="button"
                          onClick={async () => {
                            setNote("");
                            const res = await admin.verifyTenantDomain(tenant, d.host);
                            setNote(
                              res.ok
                                ? `Verified ${res.host} (${res.resolved_ips.join(", ")})`
                                : res.error || `DNS not resolving for ${res.host} yet.`,
                            );
                            reload();
                          }}
                        >
                          Verify DNS
                        </button>{" "}
                        <button
                          type="button"
                          onClick={async () => {
                            await admin.deleteTenantDomain(tenant, d.host);
                            setNote(`Removed ${d.host}`);
                            reload();
                          }}
                        >
                          Remove
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
                <form onSubmit={add.submit}>
                  <Field
                    label="Custom domain (e.g. app.clientbrand.com)"
                    value={host}
                    onValue={setHost}
                    required
                  />
                  <button disabled={add.busy}>Add CNAME domain</button>
                  <ErrorNote message={add.error} />
                  {note && <Notice>{note}</Notice>}
                </form>
              </div>
            ) : null
          }
        </Result>
      )}
    </details>
  );
}
function PlatformChannels({
  admin,
  powers,
}: {
  admin: Admin;
  powers: Capabilities;
}) {
  const [data, reload] = useLoad(() => admin.platformChannels(), [admin]);
  return (
    <>
      <ImportPlatformChannels admin={admin} reload={reload} />
      <Result value={data}>
        {(rows) => (
          <>
            <p>
              Each topic of a forum group is a channel of its own. New
              channels and topics start switched off.
            </p>
            {listedChannels(rows).map((c) => (
              <article key={c.id}>
                <h3>{c.name}</h3>
                <p>
                  {topicOf(c, rows) || c.id} · {c.default_symbol} ·{" "}
                  {c.enabled ? "On" : "Off"}
                </p>
                <Action
                  label={c.enabled ? "Disable channel" : "Enable channel"}
                  confirm="Change whether every brand receiving this channel gets signals?"
                  run={async () => {
                    await admin.change(
                      `/v1/platform/channels/${seg(c.id)}`,
                      { enabled: !c.enabled },
                      "PUT",
                    );
                    reload();
                  }}
                />
                <PlatformChannelForm
                  admin={admin}
                  channel={c}
                  reload={reload}
                  offers={powers.capabilities.includes("channels.offer")}
                />
                <Action
                  label="Remove channel"
                  confirm="Remove this channel? It disappears from every list and nothing it posts is read or sent again, even if it posts again. Its past signals are kept."
                  run={async () => {
                    await admin.removeChannel(c.id);
                    reload();
                  }}
                />
              </article>
            ))}
          </>
        )}
      </Result>
    </>
  );
}
function ImportPlatformChannels({
  admin,
  reload,
}: {
  admin: Admin;
  reload: () => void;
}) {
  const [file, setFile] = useState<File | null>(null);
  const [imported, setImported] = useState<number | null>(null);
  return (
    <details>
      <summary>Import channels from the desk</summary>
      <label>
        Desk settings export
        <input
          type="file"
          accept=".json,application/json"
          onChange={(e) => setFile(e.target.files?.[0] ?? null)}
        />
      </label>
      {file && (
        <Action
          label="Import channels"
          success=""
          run={async () => {
            const settings: unknown = JSON.parse(await file.text());
            setImported(null);
            const result = await admin.importChannels(settings);
            setImported(result.imported);
            setFile(null);
            reload();
          }}
        />
      )}
      {imported !== null && <ChannelImportOutcome imported={imported} />}
      <p>
        Import the desk's exported settings or signal channels file. Existing
        channels keep their current on/off state.
      </p>
    </details>
  );
}
function PlatformChannelForm({
  admin,
  channel,
  reload,
  offers,
}: {
  admin: Admin;
  channel: Awaited<ReturnType<Admin["platformChannels"]>>[number];
  reload: () => void;
  offers: boolean;
}) {
  const [name, setName] = useState(channel.name);
  const [symbol, setSymbol] = useState(channel.default_symbol);
  const [tenant, setTenant] = useState("");
  const [label, setLabel] = useState("");
  return (
    <>
      <Field label="Channel name" value={name} onValue={setName} />
      <Field label="Default symbol" value={symbol} onValue={setSymbol} />
      <Action
        label="Save platform channel"
        run={async () => {
          await admin.change(
            `/v1/platform/channels/${seg(channel.id)}`,
            { name, default_symbol: symbol },
            "PUT",
          );
          reload();
        }}
      />
      {offers && (
        <details>
          <summary>Offer to a brand</summary>
          <Field label="Brand ID" value={tenant} onValue={setTenant} />
          <Field label="Brand channel label" value={label} onValue={setLabel} />
          <Action
            label="Offer channel"
            run={() =>
              admin.change(
                `/v1/platform/tenants/${seg(tenant)}/channels/${seg(channel.id)}`,
                { access: "grant", label },
                "PUT",
              )
            }
          />
          <Action
            label="Withdraw channel"
            confirm="Remove this brand's access to the channel?"
            run={() =>
              admin.change(
                `/v1/platform/tenants/${seg(tenant)}/channels/${seg(channel.id)}`,
                {},
                "DELETE",
              )
            }
          />
        </details>
      )}
    </>
  );
}
function Profiles({ admin }: { admin: Admin }) {
  const [data, reload] = useLoad(() => admin.profiles(), [admin]);
  return (
    <>
      <Result value={data}>
        {(rows) => (
          <>
            {rows.map((p) => (
              <article key={p.server}>
                <h3>{p.server}</h3>
                <p>
                  {p.broker} · Updated {new Date(p.updated_ms).toLocaleString()}{" "}
                  by user {p.updated_by}
                </p>
                <Action
                  label="Delete broker profile"
                  confirm="Remove this broker connection profile? Members using it may need a new profile to connect."
                  run={async () => {
                    await admin.change(
                      `/v1/admin/native-profiles/${seg(p.server)}?expected_updated_ms=${p.updated_ms}`,
                      {},
                      "DELETE",
                    );
                    reload();
                  }}
                />
              </article>
            ))}
          </>
        )}
      </Result>
      <BrokerProfileImport admin={admin} onImported={reload} />
    </>
  );
}
function Operations({ admin }: { admin: Admin }) {
  const [status, reload] = useLoad(() => admin.status(), [admin]);
  const [hours, setHours] = useState("24");
  const [speed] = useLoad(() => admin.speed(Number(hours)), [admin, hours]);
  return (
    <>
      <button onClick={reload}>Refresh health</button>
      <Result value={status}>
        {(report) => (
          <>
            {report.services.map((s) => (
              <p key={s.service}>
                {s.service} · {s.up ? "Running" : "Down"} · {s.detail} · Last
                seen{" "}
                {s.seen_ms ? new Date(s.seen_ms).toLocaleString() : "Never"}
              </p>
            ))}
          </>
        )}
      </Result>
      <Select
        label="Speed window in hours"
        value={hours}
        onChange={setHours}
        options={["1", "6", "24", "168"]}
      />
      <Result value={speed}>
        {(report) => (
          <>
            {report.summaries.map((s) => (
              <p key={`${s.kind}-${s.who}`}>
                {s.kind} · {s.who} · {s.count} samples · Median {s.p50_ms} ms ·
                95th percentile {s.p95_ms} ms · Maximum {s.max_ms} ms
              </p>
            ))}
          </>
        )}
      </Result>
    </>
  );
}
export function localDateTime(ms: number): string {
  const date = new Date(ms);
  return new Date(ms - date.getTimezoneOffset() * 60000)
    .toISOString()
    .slice(0, 16);
}
export function dateTimeMs(value: string): number {
  const ms = new Date(value).getTime();
  if (!Number.isFinite(ms)) throw new Error("Choose a valid date and time.");
  return ms;
}
export function LiveForm({
  admin,
  original,
  reload,
}: {
  admin: Admin;
  original?: LiveAdmin;
  reload: () => void;
}) {
  const [title, setTitle] = useState(original?.title ?? "");
  const [description, setDescription] = useState(original?.description ?? "");
  const [starts, setStarts] = useState(
    original ? localDateTime(original.starts_ms) : "",
  );
  const [duration, setDuration] = useState(
    String(original?.duration_min ?? 60),
  );
  const [educator, setEducator] = useState(
    original?.educator?.id.toString() ?? "",
  );
  const [join, setJoin] = useState(original?.join_url ?? "");
  const [recording, setRecording] = useState(original?.recording_url ?? "");
  const [membersOnly, setMembersOnly] = useState(
    original?.members_only ?? true,
  );
  const [status, setStatus] = useState(original?.status ?? "scheduled");
  const task = useSubmit(async () => {
    await admin.change(
      `/v1/admin/live-calls${original ? `/${seg(original.id)}` : ""}`,
      {
        title,
        description,
        starts_ms: dateTimeMs(starts),
        duration_min: positiveId(duration),
        educator_id: educator ? positiveId(educator) : null,
        join_url: join,
        recording_url: recording,
        members_only: membersOnly,
        ...(original ? { status } : {}),
      },
      original ? "PATCH" : "POST",
    );
    reload();
  });
  return (
    <form onSubmit={task.submit}>
      <Field label="Call title" value={title} onValue={setTitle} required />
      <Multiline
        label="Description"
        value={description}
        onValue={setDescription}
      />
      <Field
        label="Starts"
        type="datetime-local"
        value={starts}
        onValue={setStarts}
        required
      />
      <Field
        label="Duration in minutes"
        inputMode="numeric"
        value={duration}
        onValue={setDuration}
      />
      <Field label="Educator user ID" value={educator} onValue={setEducator} />
      <Field label="Join URL" type="url" value={join} onValue={setJoin} />
      <Field
        label="Recording URL"
        type="url"
        value={recording}
        onValue={setRecording}
      />
      <Check
        label="Members only"
        checked={membersOnly}
        onChange={setMembersOnly}
      />
      {original && (
        <Select
          label="Status"
          value={status}
          onChange={setStatus}
          options={["scheduled", "cancelled"]}
        />
      )}
      <button disabled={task.busy}>Save call</button>
      <ErrorNote message={task.error} />
    </form>
  );
}
function LiveCalls({ admin }: { admin: Admin }) {
  const [past, setPast] = useState(false);
  const [data, reload] = useLoad(() => admin.live(past), [admin, past]);
  return (
    <>
      <Check label="Past calls" checked={past} onChange={setPast} />
      <Result value={data}>
        {(rows) => (
          <>
            {rows.map((s) => (
              <details key={s.id}>
                <summary>
                  {s.title} · {new Date(s.starts_ms).toLocaleString()} ·{" "}
                  {s.status}
                </summary>
                <LiveForm admin={admin} original={s} reload={reload} />
                <Action
                  label="Delete call"
                  confirm="Permanently delete this live call?"
                  run={async () => {
                    await admin.change(
                      `/v1/admin/live-calls/${seg(s.id)}`,
                      {},
                      "DELETE",
                    );
                    reload();
                  }}
                />
              </details>
            ))}
          </>
        )}
      </Result>
      <details>
        <summary>Add live call</summary>
        <LiveForm admin={admin} reload={reload} />
      </details>
    </>
  );
}
function VenueForm({
  admin,
  original,
  reload,
}: {
  admin: Admin;
  original?: VenueAdmin;
  reload: () => void;
}) {
  const [name, setName] = useState(original?.name ?? "");
  const [city, setCity] = useState(original?.city ?? "");
  const [address, setAddress] = useState(original?.address ?? "");
  const [description, setDescription] = useState(original?.description ?? "");
  const [membersOnly, setMembersOnly] = useState(
    original?.members_only ?? true,
  );
  const task = useSubmit(async () => {
    await admin.change(
      `/v1/admin/hubs${original ? `/${seg(original.id)}` : ""}`,
      { name, city, address, description, members_only: membersOnly },
      original ? "PATCH" : "POST",
    );
    reload();
  });
  return (
    <form onSubmit={task.submit}>
      <Field label="Hub name" value={name} onValue={setName} required />
      <Field label="City" value={city} onValue={setCity} />
      <Field label="Address" value={address} onValue={setAddress} />
      <Multiline
        label="Description"
        value={description}
        onValue={setDescription}
      />
      <Check
        label="Members only"
        checked={membersOnly}
        onChange={setMembersOnly}
      />
      <button disabled={task.busy}>Save hub</button>
      <ErrorNote message={task.error} />
    </form>
  );
}
export function EventForm({
  admin,
  venues,
  original,
  reload,
}: {
  admin: Admin;
  venues: VenueAdmin[];
  original?: EventAdmin;
  reload: () => void;
}) {
  const [title, setTitle] = useState(original?.title ?? "");
  const [description, setDescription] = useState(original?.description ?? "");
  const [kind, setKind] = useState(original?.kind === "online" ? "online" : "in person");
  const [location, setLocation] = useState(original?.location ?? "");
  const [joinUrl, setJoinUrl] = useState(original?.join_url ?? "");
  const [hub, setHub] = useState(original?.hub?.id.toString() ?? "");
  const [starts, setStarts] = useState(
    original ? localDateTime(original.starts_ms) : "",
  );
  const [ends, setEnds] = useState(
    original ? localDateTime(original.ends_ms) : "",
  );
  const [capacity, setCapacity] = useState(
    original?.capacity?.toString() ?? "",
  );
  const [cutoff, setCutoff] = useState(
    original?.cutoff_min != null ? String(original.cutoff_min / 60) : "",
  );
  const [repeat, setRepeat] = useState("does not repeat");
  const [repeatCount, setRepeatCount] = useState("4");
  const [wholeSeries, setWholeSeries] = useState(false);
  const [membersOnly, setMembersOnly] = useState(
    original?.members_only ?? true,
  );
  const [status, setStatus] = useState(original?.status ?? "scheduled");
  const online = kind === "online";
  const task = useSubmit(async () => {
    const starts_ms = dateTimeMs(starts);
    const ends_ms = dateTimeMs(ends);
    if (ends_ms <= starts_ms)
      throw new Error("The event must end after it starts.");
    if (online && !joinUrl.trim().startsWith("https://"))
      throw new Error("An online event needs a join link starting https://.");
    const body: Record<string, unknown> = {
      title,
      description,
      kind: online ? "online" : "in_person",
      location: online ? "" : location,
      hub_id: !online && hub ? positiveId(hub) : null,
      join_url: online ? joinUrl.trim() : "",
      starts_ms,
      ends_ms,
      capacity: capacity ? positiveId(capacity) : null,
      cutoff_min: cutoffMinutes(cutoff),
      members_only: membersOnly,
    };
    if (original) {
      body.status = status;
      if (wholeSeries) body.series = true;
    } else if (repeat !== "does not repeat") {
      const count = Number(repeatCount);
      if (!Number.isInteger(count) || count < 2 || count > MAX_REPEATS)
        throw new Error(`Choose 2 to ${MAX_REPEATS} dates in all.`);
      const every = repeat === "every week" ? "week" : "month";
      body.repeat = { every, count, starts_ms: repeatStarts(starts_ms, every, count) };
    }
    await admin.change(
      `/v1/admin/events${original ? `/${seg(original.id)}` : ""}`,
      body,
      original ? "PATCH" : "POST",
    );
    reload();
  });
  return (
    <form onSubmit={task.submit}>
      <Field label="Event title" value={title} onValue={setTitle} required />
      <Multiline
        label="Description"
        value={description}
        onValue={setDescription}
      />
      <Select
        label="Where it happens"
        value={kind}
        onChange={setKind}
        options={["in person", "online"]}
      />
      {online ? (
        <Field
          label="Join link"
          value={joinUrl}
          onValue={setJoinUrl}
          hint="https:// only. Shown only to people with a place."
          required
        />
      ) : (
        <>
          <label>
            Hub
            <select value={hub} onChange={(e) => setHub(e.target.value)}>
              <option value="">No hub</option>
              {venues.map((v) => (
                <option key={v.id} value={v.id}>
                  {v.name} · {v.city}
                </option>
              ))}
            </select>
          </label>
          <Field label="Location" value={location} onValue={setLocation} hint="The room or the address when there is no hub" />
        </>
      )}
      <Field
        label="Starts"
        type="datetime-local"
        value={starts}
        onValue={setStarts}
        required
      />
      <Field
        label="Ends"
        type="datetime-local"
        value={ends}
        onValue={setEnds}
        required
        min={starts}
      />
      <Field
        label="Capacity"
        value={capacity}
        onValue={setCapacity}
        hint="Leave empty for no limit: members then say I'm coming. With a limit they book a place, and a waiting list opens when it is full."
      />
      <Field
        label="Bookings close (hours before the start)"
        value={cutoff}
        onValue={setCutoff}
        hint="Leave empty to take bookings until the event ends"
      />
      {!original && (
        <>
          <Select
            label="Repeat"
            value={repeat}
            onChange={setRepeat}
            options={["does not repeat", "every week", "every month"]}
          />
          {repeat !== "does not repeat" && (
            <Field
              label="Dates in all"
              value={repeatCount}
              onValue={setRepeatCount}
              hint={`2 to ${MAX_REPEATS}. Each date is booked on its own. Monthly repeats keep the date and skip months without it.`}
            />
          )}
        </>
      )}
      {original?.series_id != null && (
        <Check
          label="Apply to this and later dates in the series (times stay as they are)"
          checked={wholeSeries}
          onChange={setWholeSeries}
        />
      )}
      <Check
        label="Members only"
        checked={membersOnly}
        onChange={setMembersOnly}
      />
      {original && (
        <Select
          label="Status"
          value={status}
          onChange={setStatus}
          options={["scheduled", "cancelled"]}
        />
      )}
      <button disabled={task.busy}>Save event</button>
      <ErrorNote message={task.error} />
    </form>
  );
}
function attendeeState(a: Attendee): string {
  if (a.state === "waiting") return `○ Waiting, number ${a.position ?? "?"}`;
  return a.attended ? "✓ Booked, came" : "● Booked";
}
function AttendeeMessage({ admin, id }: { admin: Admin; id: number }) {
  const [text, setText] = useState("");
  const [to, setTo] = useState<MessageTo>("booked");
  const [sent, setSent] = useState<string | null>(null);
  const task = useSubmit(async () => {
    if (!text.trim()) throw new Error("Write the message first.");
    const r = await admin.messageAttendees(id, text.trim(), to);
    setSent(`Sent to ${r.recipients} ${r.recipients === 1 ? "person" : "people"}.`);
    setText("");
  });
  return (
    <form onSubmit={task.submit}>
      <Multiline label="Message the attendees" value={text} onValue={setText} />
      <Select
        label="Send to"
        value={to}
        onChange={(v) => setTo(v as MessageTo)}
        options={["booked", "waiting", "everyone"]}
      />
      <button disabled={task.busy}>{task.busy ? "Sending…" : "Send message"}</button>
      <ErrorNote message={task.error} />
      {sent && <span role="status"> {sent}</span>}
    </form>
  );
}
function Attendees({ admin, id, title }: { admin: Admin; id: number; title: string }) {
  const [rows, reload] = useLoad(() => admin.attendees(id), [admin, id], true);
  const csv = useSubmit(async () => {
    const text = await admin.attendeesCsv(id);
    const url = URL.createObjectURL(new Blob([text], { type: "text/csv;charset=utf-8" }));
    const link = document.createElement("a");
    link.href = url;
    link.download = `${title.replace(/[^A-Za-z0-9 -]+/g, "").trim().replace(/\s+/g, "-").slice(0, 60) || "event"}-attendees.csv`;
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  });
  return (
    <Result value={rows}>
      {(a) => (
        <>
          <p>
            {a.booked} booked · {a.waiting} waiting · {a.attended} came
          </p>
          {a.attendees.length === 0 ? (
            <p>Nobody has booked yet. People appear here as they book or join the waiting list.</p>
          ) : (
            <table className="crm-table">
              <thead>
                <tr>
                  <th scope="col">Name</th>
                  <th scope="col">Place</th>
                  <th scope="col">Came</th>
                </tr>
              </thead>
              <tbody>
                {a.attendees.map((p) => (
                  <tr key={p.user_id}>
                    <td>{p.name || `Member ${p.user_id}`}</td>
                    <td>{attendeeState(p)}</td>
                    <td>
                      {p.state === "booked" && (
                        <label>
                          <input
                            type="checkbox"
                            checked={p.attended}
                            aria-label={`${p.name || `Member ${p.user_id}`} came`}
                            onChange={(e) => {
                              void admin.checkIn(id, p.user_id, e.target.checked).then(reload, reload);
                            }}
                          />{" "}
                          {p.attended ? "Came" : "Not yet"}
                        </label>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          <button type="button" disabled={csv.busy} onClick={() => csv.submit()}>
            {csv.busy ? "Downloading…" : "Download attendees (CSV)"}
          </button>
          <ErrorNote message={csv.error} />
          <AttendeeMessage admin={admin} id={id} />
        </>
      )}
    </Result>
  );
}
function Events({ admin }: { admin: Admin }) {
  const [past, setPast] = useState(false);
  const [venues, reloadVenues] = useLoad(() => admin.venues(), [admin]);
  const [events, reload] = useLoad(() => admin.events(past), [admin, past]);
  return (
    <>
      <h3>Hubs</h3>
      <Result value={venues}>
        {(places) => (
          <>
            {places.map((v) => (
              <details key={v.id}>
                <summary>
                  {v.name} · {v.city}
                </summary>
                <VenueForm admin={admin} original={v} reload={reloadVenues} />
                <Action
                  label="Delete hub"
                  confirm="Permanently delete this hub? Its events will remain but will no longer be linked to this hub."
                  run={async () => {
                    await admin.change(
                      `/v1/admin/hubs/${seg(v.id)}`,
                      {},
                      "DELETE",
                    );
                    reloadVenues();
                  }}
                />
              </details>
            ))}
            <details>
              <summary>Add hub</summary>
              <VenueForm admin={admin} reload={reloadVenues} />
            </details>
            <h3>Events</h3>
            <Check label="Past events" checked={past} onChange={setPast} />
            <Result value={events}>
              {(rows) => (
                <>
                  {rows.map((e) => (
                    <details key={e.id}>
                      <summary>
                        {e.title} · {new Date(e.starts_ms).toLocaleString()} ·{" "}
                        {e.kind === "online" ? "online · " : ""}
                        {e.going} booked{e.waiting ? ` · ${e.waiting} waiting` : ""}
                        {e.status === "cancelled" ? " · cancelled" : ""}
                      </summary>
                      <EventForm
                        admin={admin}
                        venues={places}
                        original={e}
                        reload={reload}
                      />
                      <h4>Attendees</h4>
                      <Attendees admin={admin} id={e.id} title={e.title} />
                      <Action
                        label="Delete event"
                        confirm="Permanently delete this event and its bookings?"
                        run={async () => {
                          await admin.change(
                            `/v1/admin/events/${seg(e.id)}`,
                            {},
                            "DELETE",
                          );
                          reload();
                        }}
                      />
                    </details>
                  ))}
                </>
              )}
            </Result>
            <details>
              <summary>Add event</summary>
              <EventForm admin={admin} venues={places} reload={reload} />
            </details>
          </>
        )}
      </Result>
    </>
  );
}
function TraderForm({
  admin,
  trader,
  reload,
}: {
  admin: Admin;
  trader: TraderAdmin;
  reload: () => void;
}) {
  const [headline, setHeadline] = useState(trader.headline);
  const [bio, setBio] = useState(trader.bio);
  const [specialities, setSpecialities] = useState(
    trader.specialities.join(", "),
  );
  const [notes, setNotes] = useState(trader.learning_notes);
  const [path, setPath] = useState(trader.path);
  const [avatar, setAvatar] = useState<File | null>(null);
  const task = useSubmit(async () => {
    await admin.change(
      `/v1/admin/traders/${seg(trader.id)}`,
      {
        headline,
        bio,
        specialities: specialities
          .split(",")
          .map((v) => v.trim())
          .filter(Boolean),
        learning_notes: notes,
        path,
      },
      "PATCH",
    );
    reload();
  });
  return (
    <>
      <form onSubmit={task.submit}>
        <Field label="Headline" value={headline} onValue={setHeadline} />
        <Multiline label="Biography" value={bio} onValue={setBio} />
        <Field
          label="Specialities"
          value={specialities}
          onValue={setSpecialities}
          hint="Separate with commas"
        />
        <Multiline label="Learning notes" value={notes} onValue={setNotes} />
        {path.map((item, i) => (
          <fieldset key={i}>
            <legend>Learning step {i + 1}</legend>
            <Select
              label="Kind"
              value={item.kind}
              onChange={(kind) =>
                setPath(
                  path.map((p, index) => (index === i ? { ...p, kind } : p)),
                )
              }
              options={["course", "lesson", "link", "note"]}
            />
            {(["title", "url", "course_id", "note"] as const).map((field) => (
              <Field
                key={field}
                label={field.replaceAll("_", " ")}
                value={item[field]}
                onValue={(value) =>
                  setPath(
                    path.map((p, index) =>
                      index === i ? { ...p, [field]: value } : p,
                    ),
                  )
                }
              />
            ))}
            <button
              type="button"
              onClick={() => setPath(path.filter((_, index) => index !== i))}
            >
              Remove step
            </button>
          </fieldset>
        ))}
        <button
          type="button"
          onClick={() =>
            setPath([
              ...path,
              { kind: "note", title: "", url: "", course_id: "", note: "" },
            ])
          }
        >
          Add learning step
        </button>
        <button disabled={task.busy}>Save trader profile</button>
        <ErrorNote message={task.error} />
      </form>
      <label>
        Avatar
        <input
          type="file"
          accept="image/png,image/jpeg,image/webp"
          onChange={(e) => setAvatar(e.target.files?.[0] ?? null)}
        />
      </label>
      {avatar && (
        <Action
          label="Upload avatar"
          run={async () => {
            await admin.avatar(trader.id, avatar);
            reload();
          }}
        />
      )}
      {trader.avatar_url && (
        <Action
          label="Remove avatar"
          run={async () => {
            await admin.change(
              `/v1/admin/traders/${seg(trader.id)}/avatar`,
              {},
              "DELETE",
            );
            reload();
          }}
        />
      )}
    </>
  );
}
function Traders({ admin }: { admin: Admin }) {
  const [data, reload] = useLoad(() => admin.traders(), [admin]);
  return (
    <Result value={data}>
      {(rows) => (
        <>
          {rows.length === 0 && (
            <p>Mark users as providers to manage their trader profiles.</p>
          )}
          {rows.map((t) => (
            <details key={t.id}>
              <summary>
                {t.name} · {t.headline}
              </summary>
              <TraderForm admin={admin} trader={t} reload={reload} />
            </details>
          ))}
        </>
      )}
    </Result>
  );
}
function Section({
  section,
  admin,
  powers,
  reload,
}: {
  section: CrmSection;
  admin: Admin;
  powers: Capabilities;
  reload: () => void;
}) {
  switch (section) {
    case "members":
      return <Members admin={admin} powers={powers} />;
    case "users":
      return <Users admin={admin} powers={powers} />;
    case "roles":
      return <Roles admin={admin} powers={powers} />;
    case "accounts":
      return <Accounts admin={admin} />;
    case "channels":
      return <Channels admin={admin} powers={powers} />;
    case "branding":
      return <Branding admin={admin} powers={powers} reload={reload} />;
    case "telegram":
      return <Telegram admin={admin} />;
    case "audit":
      return <Audit admin={admin} />;
    case "brands":
      return <Brands admin={admin} />;
    case "partners":
      return <PartnerApplications admin={admin} />;
    case "platform-channels":
      return <PlatformChannels admin={admin} powers={powers} />;
    case "profiles":
      return <Profiles admin={admin} />;
    case "platform-audit":
      return <Audit admin={admin} platform />;
    case "operations":
      return <Operations admin={admin} />;
    case "live":
      return <LiveCalls admin={admin} />;
    case "events":
      return <Events admin={admin} />;
    case "traders":
      return <Traders admin={admin} />;
    case "training":
      return <TrainingCmsSection admin={admin} />;
  }
}
const SECTION_PRESENTATION: Record<
  CrmSection,
  { group: string; purpose: string }
> = {
  members: {
    group: "People",
    purpose:
      "Keep member contacts, account links and signal access in one place.",
  },
  users: {
    group: "People",
    purpose:
      "Manage sign-in access, roles, channel grants and registered devices.",
  },
  roles: {
    group: "People",
    purpose:
      "Give each team member the permissions they need to manage the brand.",
  },
  accounts: {
    group: "Broker",
    purpose:
      "See the MT5 accounts members have added.",
  },
  channels: {
    group: "Broker",
    purpose:
      "Name the brand's channels; members granted a channel receive its signals.",
  },
  profiles: {
    group: "Broker",
    purpose:
      "Manage the encrypted broker connection profiles supplied by your desk.",
  },
  live: {
    group: "Community",
    purpose: "Schedule member calls, manage join links and publish recordings.",
  },
  events: {
    group: "Community",
    purpose:
      "Manage hubs, event capacity and the members who have reserved places.",
  },
  traders: {
    group: "Community",
    purpose: "Publish trader biographies, avatars and useful learning paths.",
  },
  training: {
    group: "Community",
    purpose: "Publish custom brand training courses and review Step 0 Safeguarding Holds.",
  },
  branding: {
    group: "Brand",
    purpose:
      "Set the brand identity, registration policy and member feature switches.",
  },
  telegram: {
    group: "Brand",
    purpose:
      "Connect the brand bot and the signal groups it manages for members.",
  },
  audit: {
    group: "Brand",
    purpose: "Review who changed the brand and when each action happened.",
  },
  partners: {
    group: "Platform",
    purpose: "Approve brands and partners, record what brands pay and what partners are owed.",
  },
  brands: {
    group: "Platform",
    purpose:
      "Create brand workspaces, appoint owners and manage their availability.",
  },
  "platform-channels": {
    group: "Platform",
    purpose: "Manage shared signal channels and the brands that receive them.",
  },
  "platform-audit": {
    group: "Platform",
    purpose: "Review administration activity across every brand workspace.",
  },
  operations: {
    group: "Platform",
    purpose: "Check service health and measured delivery and execution speed.",
  },
};
const CRM_GROUP_ORDER = [
  "People",
  "Broker",
  "Community",
  "Brand",
  "Platform",
];

export function CrmWorkspace({
  powers,
  hub,
  reload,
  section,
}: {
  powers: Capabilities;
  hub: ReturnType<typeof useApp>["hub"];
  reload: () => void;
  /** From the address, so a section can be linked, reloaded and gone back to. */
  section?: string | undefined;
}) {
  const [tenantId, setTenantId] = useState(powers.tenant.id);
  const platformAdmin = useMemo(() => new Admin(hub), [hub, hub.session.reviewContext]);
  const [brands, reloadBrands] = useLoad(
    () =>
      powers.acts_on_other_brands
        ? platformAdmin.tenants()
        : Promise.resolve([]),
    [platformAdmin, powers.acts_on_other_brands],
  );
  const [navigationOpen, setNavigationOpen] = useState(false);
  const [looking, setLooking] = useState("");
  const navigationId = useId();
  const heading = useRef<HTMLHeadingElement>(null);
  const admin = useMemo(
    () => new Admin(hub, tenantId === powers.tenant.id ? undefined : tenantId),
    [hub, tenantId, powers.tenant.id, hub.session.reviewContext],
  );
  const acting = tenantId !== powers.tenant.id;
  const selectedTenant = acting
    ? brands.state === "ready"
      ? brands.value.find((b) => b.tenant.id === tenantId)?.tenant
      : null
    : powers.tenant;
  const scopedPowers = selectedTenant
    ? { ...powers, tenant: selectedTenant }
    : null;
  const hiddenWhenActing = [
    "brands",
    "partners",
    "platform-channels",
    "platform-audit",
    "operations",
    "reports",
    "import",
  ];
  const visible = visibleCrmSections(powers.capabilities).filter(
    (s) => !acting || !hiddenWhenActing.includes(s.key),
  );
  const selected = visible.find((s) => s.key === section) ?? visible[0];
  const words = looking.toLowerCase().split(/\s+/).filter(Boolean);
  const shown = visible.filter((s) => {
    const { group, purpose } = SECTION_PRESENTATION[s.key];
    const text = `${s.title} ${group} ${purpose}`.toLowerCase();
    return words.every((w) => text.includes(w));
  });
  return (
    <div className="crm-workspace">
      <header className="crm-context">
        <div>
          <p className="crm-eyebrow">Brand workspace</p>
          <p className="crm-brand-title">
            Managing {scopedPowers?.tenant.name ?? tenantId}
          </p>
          <p className="crm-context-note">
            {acting
              ? "Acting in another brand. Changes apply to this workspace."
              : "Your team, members and brand settings."}
          </p>
        </div>
        {powers.acts_on_other_brands && (
          <Result value={brands}>
            {(rows) => (
              <label className="crm-brand-select">
                Acting brand
                <select
                  value={tenantId}
                  onChange={(e) => setTenantId(e.target.value)}
                >
                  <option value={powers.tenant.id}>{powers.tenant.name}</option>
                  {rows
                    .filter((b) => b.tenant.id !== powers.tenant.id)
                    .map((b) => (
                      <option key={b.tenant.id} value={b.tenant.id}>
                        {b.tenant.name}
                      </option>
                    ))}
                </select>
              </label>
            )}
          </Result>
        )}
      </header>
      {selected && scopedPowers ? (
        <div className="crm-layout">
          <nav
            className="crm-nav"
            aria-label="Brand admin sections"
            data-open={navigationOpen || words.length > 0}
          >
            <input
              type="search"
              className="crm-nav-search"
              value={looking}
              onChange={(e) => setLooking(e.target.value)}
              placeholder="Search admin settings"
              aria-label="Search admin settings"
              autoComplete="off"
            />
            <button
              className="crm-nav-toggle"
              type="button"
              aria-expanded={navigationOpen}
              aria-controls={navigationId}
              onClick={() => setNavigationOpen((open) => !open)}
            >
              Browse admin sections{" "}
              <span aria-hidden="true">{navigationOpen ? "−" : "+"}</span>
            </button>
            <div className="crm-nav-groups" id={navigationId}>
              {shown.length === 0 && (
                <p role="status" className="muted small">
                  Nothing found for “{looking.trim()}”.
                </p>
              )}
              {CRM_GROUP_ORDER.map((group) => {
                const sections = shown.filter(
                  (s) => SECTION_PRESENTATION[s.key].group === group,
                );
                return (
                  sections.length > 0 && (
                    <div className="crm-nav-group" key={group}>
                      <p className="crm-nav-label">{group}</p>
                      {sections.map((s) => (
                        <button
                          type="button"
                          key={s.key}
                          aria-current={
                            s.key === selected.key ? "page" : undefined
                          }
                          onClick={() => {
                            navigate(`/admin/${s.key}`);
                            setNavigationOpen(false);
                            setLooking("");
                            window.requestAnimationFrame(() =>
                              heading.current?.focus(),
                            );
                          }}
                        >
                          <span>{s.title}</span>
                          {s.key === selected.key && (
                            <span aria-hidden="true" className="crm-nav-marker">
                              ›
                            </span>
                          )}
                        </button>
                      ))}
                    </div>
                  )
                );
              })}
            </div>
          </nav>
          <section
            className="crm-content"
            aria-labelledby={`${navigationId}-heading`}
          >
            <header className="crm-section-header">
              <p className="crm-eyebrow">
                {SECTION_PRESENTATION[selected.key].group}
              </p>
              <h2 ref={heading} tabIndex={-1} id={`${navigationId}-heading`}>
                {selected.title}
              </h2>
              <p>{SECTION_PRESENTATION[selected.key].purpose}</p>
            </header>
            <div className="crm-section-body">
              <Section
                key={`${tenantId}-${selected.key}`}
                section={selected.key}
                admin={admin}
                powers={scopedPowers}
                reload={() => {
                  if (!acting) reload();
                  reloadBrands();
                }}
              />
            </div>
          </section>
        </div>
      ) : acting && brands.state === "loading" ? (
        <Loading what="brand permissions" />
      ) : (
        <p>Your role has nothing to manage here.</p>
      )}
    </div>
  );
}
export function CrmPage({ section }: { section?: string | undefined } = {}) {
  const { hub, user } = useApp();
  const context = hub.session.reviewContext;
  const scope = useRef({context, revision: 0});
  if (scope.current.context !== context) scope.current = {context, revision: scope.current.revision + 1};
  const admin = useMemo(() => new Admin(hub), [hub, user?.id, user?.tenant_id, context]);
  const [powers, reload] = useLoad(() => admin.capabilities(), [admin, user?.id, user?.tenant_id, user?.role], true);
  useEffect(() => {
    const refresh = () => { if (document.visibilityState === 'visible') reload(); };
    const timer = window.setInterval(refresh, 15000);
    document.addEventListener('visibilitychange', refresh);
    window.addEventListener('focus', refresh);
    return () => { window.clearInterval(timer); document.removeEventListener('visibilitychange', refresh); window.removeEventListener('focus', refresh); };
  }, [reload]);
  return (
    <Page
      title="Brand admin"
      intro="Manage your members and team, review broker access and keep your brand running."
    >
      <Result value={powers}>
        {(p) => <><CrmWorkspace key={`${scope.current.revision}:${p.member_id}:${p.tenant.id}:${p.owner}:${p.acts_on_other_brands}:${[...p.capabilities].sort().join(',')}`} powers={p} hub={hub} reload={reload} section={section} /></>}
      </Result>
    </Page>
  );
}

