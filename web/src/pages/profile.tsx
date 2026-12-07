import { useEffect, useState } from "react";
import {
  object,
  str,
  unknownValue,
  withDefault,
} from "../api/decode";
import { Problem } from "../api/http";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import {
  ErrorNote,
  Field,
  Loading,
  Notice,
  Page,
  useLoad,
  useSubmit,
} from "../ui/ui";

const profileDecoder = object({
  user: object({
    name: withDefault(str, ""),
    whatsapp: withDefault(str, ""),
    telegram: withDefault(str, ""),
  }),
});
export function ProfilePage() {
  const { hub } = useApp();
  const [profile, reload] = useLoad(
    () => hub.call("/v1/me", profileDecoder),
    [hub],
  );
  const [name, setName] = useState("");
  const [whatsapp, setWhatsapp] = useState("");
  const [telegram, setTelegram] = useState("");
  const [saved, setSaved] = useState(false);
  const [telegramUrl, setTelegramUrl] = useState<string | null>(null);
  useEffect(() => {
    if (profile.state === "ready") {
      setName(profile.value.user.name);
      setWhatsapp(profile.value.user.whatsapp);
      setTelegram(profile.value.user.telegram);
    }
  }, [profile]);
  const save = useSubmit(async () => {
    await hub.call("/v1/me/profile", unknownValue, {
      method: "PATCH",
      body: {
        name: name.trim(),
        whatsapp: whatsapp.trim(),
        telegram: telegram.trim(),
      },
    });
    setSaved(true);
    reload();
  });
  const link = useSubmit(async () => {
    const result = await hub.call(
      "/v1/me/telegram/link",
      object({ url: str, bot: str }),
      { method: "POST" },
    );
    const url = new URL(result.url);
    if (url.protocol !== "https:" || url.hostname !== "t.me")
      throw new Problem("The Telegram link is invalid. Contact staff.");
    setTelegramUrl(url.href);
  });
  return (
    <Page title="Your details">
      <p>
        <Link to="/account">Your account</Link>
      </p>
      {profile.state === "loading" && <Loading what="your details" />}
      {profile.state === "failed" && (
        <>
          <ErrorNote message={profile.message} />
          <button onClick={reload}>Try again</button>
        </>
      )}
      {saved && <Notice>Your details have been saved.</Notice>}
      {profile.state === "ready" && (
        <form className="card form" onSubmit={save.submit}>
          <Field
            label="Name"
            autoComplete="name"
            value={name}
            onValue={setName}
          />
          <Field
            label="WhatsApp number"
            type="tel"
            autoComplete="tel"
            hint="Include the international country code."
            value={whatsapp}
            onValue={setWhatsapp}
          />
          <Field
            label="Telegram username"
            value={telegram}
            onValue={setTelegram}
          />
          <ErrorNote message={save.error} />
          <button className="primary" disabled={save.busy}>
            {save.busy ? "Saving…" : "Save details"}
          </button>
        </form>
      )}
      <section className="card">
        <h2>Link Telegram</h2>
        <p>
          Open the brand's bot to connect your Telegram account to your
          membership.
        </p>
        <ErrorNote message={link.error} />
        <button disabled={link.busy} onClick={() => link.submit()}>
          Create Telegram link
        </button>
        {telegramUrl && (
          <p>
            <a href={telegramUrl} target="_blank" rel="noopener noreferrer">
              Open Telegram
            </a>
          </p>
        )}
      </section>
    </Page>
  );
}
