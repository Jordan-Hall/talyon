"""The Telegram side of signal trading: list channels, export history, watch live.

A bot cannot read a channel you merely subscribe to — it only sees channels it
has been added to. Signal channels belong to their providers, so the only thing
that can read them is a client logged in as you. That is what this is: the
official Telegram client API, your account, read-only.

Three jobs, one login:

    python tools/telegram_signals.py channels
    python tools/telegram_signals.py export --out data/signals
    python tools/telegram_signals.py watch --engine http://127.0.0.1:8791 --token …
    python tools/telegram_signals.py watch --engine … --token … \
        --hub http://127.0.0.1:8795 --hub-token-file secrets/hub/ingest.token

`channels` lists what your account can see, so you can pick the signal ones.
`export` writes each channel's whole history as JSONL, which is what the
backtest reads. `watch` pushes new messages, edits and replies to the engine as
they arrive — the webhook, with this as the thing calling it.

Nothing here places an order. The engine decides what a message means and
whether to act on it, so this stays a transport and the trading rules stay in
one place.
"""

from __future__ import annotations

import argparse
import asyncio
import json
import os
import pathlib
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
import uuid


_audit_lock = threading.Lock()


def reply_fields(msg) -> tuple[int | None, int | None]:
    """The message a post replies to, and the forum topic it was posted in.

    In a forum group every post replies to something: a post at the top of a
    topic carries the topic's id as ``reply_to_msg_id`` (with ``forum_topic``
    set), and a reply inside a topic carries the topic as ``reply_to_top_id``.
    The engine needs the two apart: a reply to a signal manages that signal, a
    post in the topic is the trader speaking to the whole topic. Outside a
    forum the topic is None and ``reply_to`` is what it always was.
    """
    head = getattr(msg, "reply_to", None)
    if head is None:
        return None, None
    reply_to = getattr(head, "reply_to_msg_id", None)
    if not getattr(head, "forum_topic", False):
        return reply_to, None
    return reply_to, getattr(head, "reply_to_top_id", None) or reply_to


class TopicTitles:
    """Forum topic titles, so each topic shows by its trader's name.

    Each topic of a forum group is a channel of its own on the hub and the
    engine, named after the topic. A title is never waited for: a post goes
    out at once, with its topic's title when it is already known. The first
    time a forum group is seen its topics are listed in the background, a
    topic missing from that list is looked up on its own, and a topic created
    or renamed while watching is learnt from Telegram's own notice of it.
    """

    def __init__(self, fetch_all=None, fetch_some=None):
        # fetch_all(chat_id) -> {topic: title}; fetch_some(chat_id, [topic]) -> {topic: title}.
        self.fetch_all = fetch_all
        self.fetch_some = fetch_some
        self.titles: dict[tuple[int, int], str] = {}
        self.listed: set[int] = set()
        self.asked: set[tuple[int, int]] = set()

    def get(self, chat_id: int, topic: int | None) -> str | None:
        if topic is None:
            return None
        return self.titles.get((chat_id, topic))

    def learn(self, chat_id: int, found: dict) -> None:
        for topic, title in (found or {}).items():
            title = (title or "").strip()
            if title:
                self.titles[(chat_id, int(topic))] = title

    def notice(self, chat_id: int, msg) -> bool:
        """Learns from a topic being created or renamed; True for such a notice."""
        action = getattr(msg, "action", None)
        name = type(action).__name__ if action is not None else ""
        if name not in ("MessageActionTopicCreate", "MessageActionTopicEdit"):
            return False
        title = getattr(action, "title", None)
        if title:
            # A new topic's id is the id of the notice that created it.
            topic = msg.id if name == "MessageActionTopicCreate" else reply_fields(msg)[1]
            if topic is not None:
                self.learn(chat_id, {topic: title})
        return True

    async def look_up(self, chat_id: int, topic: int | None) -> None:
        """Fills in what is missing; any failure leaves the title unknown."""
        if topic is None or (chat_id, topic) in self.titles:
            return
        try:
            if chat_id not in self.listed and self.fetch_all is not None:
                self.listed.add(chat_id)
                self.learn(chat_id, await self.fetch_all(chat_id))
            if (chat_id, topic) not in self.titles and (chat_id, topic) not in self.asked and self.fetch_some is not None:
                self.asked.add((chat_id, topic))
                self.learn(chat_id, await self.fetch_some(chat_id, [topic]))
        except Exception as e:  # noqa: BLE001 - a title is never worth a missed post
            print(f"  topic titles for {chat_id} not read ({type(e).__name__})", flush=True)


def telethon_topic_fetchers(c):
    """Reads a forum group's topic titles through Telethon (1.44: messages.*)."""
    from telethon.tl import functions

    def titles(result) -> dict:
        return {t.id: getattr(t, "title", "") for t in getattr(result, "topics", []) if getattr(t, "id", None)}

    async def fetch_all(chat_id: int) -> dict:
        peer = await c.get_input_entity(chat_id)
        found: dict = {}
        offset_date, offset_id, offset_topic = None, 0, 0
        for _ in range(10):
            page = await c(functions.messages.GetForumTopicsRequest(peer=peer, offset_date=offset_date, offset_id=offset_id,
                                                                    offset_topic=offset_topic, limit=100))
            topics = list(getattr(page, "topics", []))
            found.update(titles(page))
            if len(topics) < 100:
                break
            last = topics[-1]
            offset_date, offset_id, offset_topic = getattr(last, "date", None), getattr(last, "top_message", 0), last.id
        return found

    async def fetch_some(chat_id: int, topics: list[int]) -> dict:
        peer = await c.get_input_entity(chat_id)
        return titles(await c(functions.messages.GetForumTopicsByIDRequest(peer=peer, topics=topics)))

    return fetch_all, fetch_some


def deliver_signal(url: str, token: str, payload: dict, audit_path: pathlib.Path) -> str:
    """Journal receipt and actual outcome. Never retry an ambiguous trade request."""
    from datetime import datetime, timezone
    delivery_id = uuid.uuid4().hex

    def record(event: str, **fields) -> None:
        row = {"event": event, "delivery_id": delivery_id, "at": datetime.now(timezone.utc).isoformat(),
               "channel_id": payload["channel_id"], "message_id": payload["message_id"], **fields}
        with _audit_lock:
            audit_path.parent.mkdir(parents=True, exist_ok=True)
            with audit_path.open("a", encoding="utf-8") as fh:
                fh.write(json.dumps(row, ensure_ascii=False) + "\n")
                fh.flush()
                os.fsync(fh.fileno())

    # Preserve the message even when the engine is unavailable. This file is
    # private runtime data, never an automatic replay queue.
    record("received", payload=payload)
    request = urllib.request.Request(url, data=json.dumps(payload).encode("utf-8"), method="POST")
    request.add_header("content-type", "application/json")
    if token:
        request.add_header("authorization", f"Bearer {token}")
    try:
        with urllib.request.urlopen(request, timeout=15) as response:
            result = json.loads(response.read(64 * 1024))
        if not isinstance(result, dict) or not isinstance(result.get("outcome"), str) \
                or result["outcome"] not in {"ignored", "queued", "placed", "managed", "failed"}:
            raise ValueError("unrecognised engine acknowledgement")
    except (urllib.error.URLError, OSError, ValueError) as exc:
        # The request may have reached the broker. Do not claim rejection or
        # retry on a timeout/invalid response. Reconcile using the journal.
        detail = f"http_{exc.code}" if isinstance(exc, urllib.error.HTTPError) else type(exc).__name__
        record("delivery_uncertain", reason=detail)
        return f"delivery_uncertain ({detail}); reconcile before replay"
    record("engine_result", result=result)
    reason = str(result.get("reason", "")).replace("\n", " ")[:240]
    return result["outcome"] + (f" ({reason})" if reason else "")

def deliver_hub(url: str, token: str, payload: dict, audit_path: pathlib.Path) -> str:
    """Hand the same message to gd-hub, which fans it out to the apps.

    Independent of the engine: it runs beside the engine's post, never
    before it, and whatever happens here (hub down, slow, refusing) cannot
    change what the engine is sent or how its answer is read.
    """
    kind, outcome = _hub_attempt(url, token, payload)
    if kind == "retry":
        # Hub down or restarting: keep the message for the retry thread. A 4xx
        # is the hub's final refusal and is never queued.
        if spool_append(audit_path, payload):
            outcome += "; spooled"
    audit_row(audit_path, "hub_result", channel_id=payload["channel_id"],
              message_id=payload["message_id"], outcome=outcome)
    return outcome


class _KeepAlivePoster:
    """Thread-safe persistent HTTP/HTTPS keep-alive poster so live Telegram
    signals never pay a fresh TCP+TLS handshake on every message."""
    def __init__(self, timeout: float = 10.0) -> None:
        self._timeout = timeout
        self._lock = threading.Lock()
        self._conns: dict[tuple[str, str, int], object] = {}

    def post_json(self, url: str, headers: dict[str, str], body: bytes) -> tuple[int, bytes]:
        import http.client
        import urllib.parse
        parsed = urllib.parse.urlsplit(url)
        scheme = (parsed.scheme or "http").lower()
        host = parsed.hostname or "127.0.0.1"
        port = parsed.port or (443 if scheme == "https" else 80)
        path = parsed.path + (f"?{parsed.query}" if parsed.query else "")
        key = (scheme, host, port)
        req_headers = {**headers, "Connection": "keep-alive", "Content-Length": str(len(body))}
        with self._lock:
            for attempt in range(2):
                conn = self._conns.get(key)
                if conn is None:
                    conn = (
                        http.client.HTTPSConnection(host, port, timeout=self._timeout)
                        if scheme == "https"
                        else http.client.HTTPConnection(host, port, timeout=self._timeout)
                    )
                    self._conns[key] = conn
                try:
                    conn.request("POST", path, body=body, headers=req_headers)
                    resp = conn.getresponse()
                    data = resp.read(64 * 1024)
                    return resp.status, data
                except Exception:
                    try:
                        conn.close()
                    except Exception:
                        pass
                    self._conns.pop(key, None)
                    if attempt == 1:
                        raise


_hub_poster = _KeepAlivePoster(timeout=10.0)


def _hub_attempt(url: str, token: str, payload: dict) -> tuple[str, str]:
    """One POST to the hub: ("ok" | "final" | "retry", outcome text).

    "final" is a 4xx refusal; "retry" is a 5xx, a connection error or any
    other exception (the hub must never take the watcher down).
    """
    body = json.dumps(payload).encode("utf-8")
    headers = {"content-type": "application/json", "authorization": f"Bearer {token}"}
    try:
        status, raw = _hub_poster.post_json(url, headers, body)
        if status >= 400:
            return ("retry" if status >= 500 else "final"), f"failed (http_{status})"
        result = json.loads(raw)
        return "ok", str(result.get("outcome", "?")) if isinstance(result, dict) else "?"
    except Exception as exc:  # noqa: BLE001
        return "retry", f"failed ({type(exc).__name__})"


def audit_row(audit_path: pathlib.Path, event: str, **fields) -> None:
    from datetime import datetime, timezone
    row = {"event": event, "at": datetime.now(timezone.utc).isoformat(), **fields}
    try:
        with _audit_lock:
            audit_path.parent.mkdir(parents=True, exist_ok=True)
            with audit_path.open("a", encoding="utf-8") as fh:
                fh.write(json.dumps(row, ensure_ascii=False) + "\n")
    except OSError:
        pass


# Pinned posts: each watched channel's "how to take the trade" rules, sent to
# the hub's own route (docs/plans/2026-11-24-pinned-rules.md, "Watcher -> hub").
# The whole pinned set goes each time and replaces what the hub held, so an
# unpinned post disappears. Nothing is spooled: a failed send waits for the
# next pass.
PINS_ROUTE = "/v1/ingest/telegram/pins"
PINS_MAX = 50
PIN_TEXT_MAX = 16 * 1024  # bytes of UTF-8
PIN_PASS_S = 30 * 60
PIN_DEBOUNCE_S = 5.0


def cap_utf8(text: str, limit: int = PIN_TEXT_MAX) -> str:
    """At most ``limit`` bytes of UTF-8, never cutting a character in half."""
    raw = text.encode("utf-8")
    if len(raw) <= limit:
        return text
    return raw[:limit].decode("utf-8", errors="ignore")


def pin_entry(msg, topic_title: str | None = None) -> dict | None:
    """One pinned post for the hub, or None for a media-only or empty pin."""
    text = getattr(msg, "message", None) or ""
    if not text.strip() or getattr(msg, "id", None) is None:
        return None
    date = getattr(msg, "date", None)
    entry = {"message_id": int(msg.id), "text": cap_utf8(text),
             "at_ms": int(date.timestamp() * 1000) if date is not None else 0}
    # Only for a post inside a forum topic: the same rule the signal path uses.
    _, topic = reply_fields(msg)
    if topic is not None:
        entry["topic_id"] = topic
        if topic_title:
            entry["topic"] = topic_title
    return entry


def pins_payload(channel_id: int, channel: str, msgs, title_of=lambda topic: None) -> dict:
    """The body of POST /v1/ingest/telegram/pins: the channel's whole pinned set."""
    pins = []
    for msg in list(msgs or [])[:PINS_MAX]:
        _, topic = reply_fields(msg)
        entry = pin_entry(msg, title_of(topic) if topic is not None else None)
        if entry is not None:
            pins.append(entry)
    return {"channel_id": channel_id, "channel": channel, "pins": pins}


def marked_peer_id(peer) -> int | None:
    """Telethon's marked id for a Peer: user id, -chat id, -100<channel id>."""
    name = type(peer).__name__
    if name == "PeerChannel":
        return -(10 ** 12 + int(peer.channel_id))
    if name == "PeerChat":
        return -int(peer.chat_id)
    if name == "PeerUser":
        return int(peer.user_id)
    return None


def pinned_update_chat(update) -> int | None:
    """The chat a Telegram pin-change update is about, or None for any other update."""
    name = type(update).__name__
    if name == "UpdatePinnedChannelMessages":
        return -(10 ** 12 + int(update.channel_id))
    if name == "UpdatePinnedMessages":
        return marked_peer_id(getattr(update, "peer", None))
    return None


def deliver_pins(url: str, token: str, payload: dict, audit_path: pathlib.Path) -> str:
    """One POST of a channel's pinned set; the outcome text. Never raises."""
    try:
        request = urllib.request.Request(url, data=json.dumps(payload).encode("utf-8"), method="POST")
        request.add_header("content-type", "application/json")
        request.add_header("authorization", f"Bearer {token}")
        with urllib.request.urlopen(request, timeout=10) as response:
            result = json.loads(response.read(64 * 1024))
        if isinstance(result, dict) and result.get("ok"):
            outcome = f"stored {result.get('stored', '?')}"
        else:
            outcome = "failed (unrecognised answer)"
    except urllib.error.HTTPError as exc:
        outcome = f"failed (http_{exc.code})"
    except Exception as exc:  # noqa: BLE001 - the hub must never take the watcher down
        outcome = f"failed ({type(exc).__name__})"
    try:
        audit_row(audit_path, "pins_sent", channel_id=payload.get("channel_id"),
                  pins=len(payload.get("pins", [])), outcome=outcome)
    except Exception:  # noqa: BLE001
        pass
    return outcome


class PinWatch:
    """Keeps the hub's copy of each watched channel's pinned posts current.

    ``fetch(chat_id)`` is async and returns ``(channel title, pinned messages)``;
    ``send(payload)`` is a blocking POST run off the event loop and returns the
    outcome text. A pass runs at start-up and every 30 minutes, and a few
    seconds after Telegram reports a pin change or a known pin is edited (the
    delay folds a burst of changes into one send). Every failure is logged
    and left for the next pass.
    """

    def __init__(self, channels, fetch, send, topics: TopicTitles | None = None,
                 debounce: float = PIN_DEBOUNCE_S, title_wait: float = 10.0, fetch_wait: float = 60.0):
        self.channels = set(channels)
        self.fetch = fetch
        self.send = send
        self.topics = topics
        self.debounce = debounce
        self.title_wait = title_wait
        self.fetch_wait = fetch_wait
        self.known: dict[int, set[int]] = {}
        self._locks: dict[int, asyncio.Lock] = {}
        self._pending: dict[int, asyncio.Task] = {}
        self._tasks: set = set()

    async def refresh(self, chat_id: int) -> str | None:
        """Fetches and sends one channel's pins; the outcome, or None when not sent."""
        lock = self._locks.setdefault(chat_id, asyncio.Lock())
        async with lock:
            try:
                channel, msgs = await asyncio.wait_for(self.fetch(chat_id), self.fetch_wait)
            except Exception as e:  # noqa: BLE001 - try again at the next pass
                print(f"  pins {chat_id}: not read ({type(e).__name__})", flush=True)
                return None
            msgs = list(msgs or [])[:PINS_MAX]
            # Media-only pins count as pinned too: a caption added later is an edit.
            self.known[chat_id] = {int(m.id) for m in msgs if getattr(m, "id", None) is not None}
            if self.topics is not None:
                for topic in sorted({t for t in (reply_fields(m)[1] for m in msgs) if t is not None}):
                    if self.topics.get(chat_id, topic) is None:
                        try:
                            # This pass is its own task, so waiting here holds up no post.
                            await asyncio.wait_for(self.topics.look_up(chat_id, topic), self.title_wait)
                        except Exception:  # noqa: BLE001 - sent without the title
                            pass
            title_of = (lambda t: self.topics.get(chat_id, t)) if self.topics is not None else (lambda t: None)
            payload = pins_payload(chat_id, channel, msgs, title_of)
            try:
                outcome = await asyncio.to_thread(self.send, payload)
            except Exception as e:  # noqa: BLE001
                outcome = f"failed ({type(e).__name__})"
            print(f"pins {channel}: {len(payload['pins'])} sent -> {outcome}", flush=True)
            return outcome

    async def safe_refresh(self, chat_id: int) -> str | None:
        """refresh, with anything unexpected logged rather than ending the caller."""
        try:
            return await self.refresh(chat_id)
        except Exception as e:  # noqa: BLE001 - the next pass tries again
            print(f"  pins {chat_id}: pass failed ({type(e).__name__})", flush=True)
            return None

    def poke(self, chat_id: int) -> bool:
        """Schedules a send for a watched channel a few seconds from now (debounced)."""
        if chat_id not in self.channels:
            return False
        old = self._pending.get(chat_id)
        if old is not None and not old.done():
            old.cancel()  # still waiting: only a sleeping task is ever in _pending

        async def later() -> None:
            await asyncio.sleep(self.debounce)
            if self._pending.get(chat_id) is task:
                del self._pending[chat_id]
            await self.safe_refresh(chat_id)

        task = asyncio.create_task(later())
        self._pending[chat_id] = task
        self._tasks.add(task)  # held until done, as the event loop keeps only weak references
        task.add_done_callback(self._tasks.discard)
        return True

    def edited(self, chat_id: int, msg) -> bool:
        """An edit of a post known to be pinned (or flagged pinned) re-sends the set."""
        mid = getattr(msg, "id", None)
        if mid in self.known.get(chat_id, set()) or getattr(msg, "pinned", False):
            return self.poke(chat_id)
        return False

    async def on_update(self, update) -> None:
        """events.Raw handler for UpdatePinnedChannelMessages / UpdatePinnedMessages."""
        chat_id = pinned_update_chat(update)
        if chat_id is not None:
            self.poke(chat_id)

    async def run(self, every: float = PIN_PASS_S) -> None:
        """Start-up pass, then one every ``every`` seconds."""
        while True:
            for chat_id in sorted(self.channels):
                await self.safe_refresh(chat_id)
            await asyncio.sleep(every)


# Hub retry spool. One JSON line per undelivered message, next to the audit
# log. The hub dedupes on channel_id + message_id, so a retry may repeat a
# delivery the hub already took (say it answered 502 after storing it); that
# is harmless. The hub URL and token are not stored, the retry uses the live ones.
SPOOL_NAME = "hub_spool.jsonl"
# A trading signal is only worth sending while it is fresh: past 15 minutes it is
# dropped, never pushed to members late.
SPOOL_MAX_AGE_S = 15 * 60
SPOOL_EVERY_S = 30
_spool_lock = threading.Lock()


def spool_path(audit_path: pathlib.Path) -> pathlib.Path:
    return audit_path.parent / SPOOL_NAME


def spool_append(audit_path: pathlib.Path, payload: dict, now: float | None = None) -> bool:
    line = json.dumps({"queued_at": time.time() if now is None else now, "payload": payload},
                      ensure_ascii=False)
    try:
        with _spool_lock:
            path = spool_path(audit_path)
            path.parent.mkdir(parents=True, exist_ok=True)
            with path.open("a", encoding="utf-8") as fh:
                fh.write(line + "\n")
        return True
    except OSError:
        return False


def retry_spool(url: str, token: str, audit_path: pathlib.Path, now: float | None = None) -> int:
    """One pass over the spool, oldest first. Returns how many lines left it.

    A line leaves when the hub took it, refused it (4xx) or it is over 15 minutes
    old (audited as dropped_after_15m). Anything else stays for the next pass.
    The network calls run outside the lock; lines appended meanwhile survive.
    """
    now = time.time() if now is None else now
    path = spool_path(audit_path)
    with _spool_lock:
        try:
            lines = [ln for ln in path.read_text(encoding="utf-8").splitlines() if ln.strip()]
        except OSError:
            return 0
    done: list[str] = []
    for line in lines:
        try:
            item = json.loads(line)
            payload = item["payload"]
            queued_at = float(item["queued_at"])
            payload["channel_id"], payload["message_id"]
        except (ValueError, KeyError, TypeError):
            done.append(line)  # unreadable, nothing to retry
            continue
        if now - queued_at > SPOOL_MAX_AGE_S:
            audit_row(audit_path, "hub_result", channel_id=payload["channel_id"],
                      message_id=payload["message_id"], outcome="dropped_after_15m")
            done.append(line)
            continue
        kind, outcome = _hub_attempt(url, token, payload)
        if kind == "retry":
            continue
        audit_row(audit_path, "hub_result", channel_id=payload["channel_id"],
                  message_id=payload["message_id"], outcome=f"{outcome} (retry)")
        done.append(line)
    if done:
        gone = set(done)
        with _spool_lock:
            try:
                current = [ln for ln in path.read_text(encoding="utf-8").splitlines() if ln.strip()]
            except OSError:
                return len(done)
            kept = [ln for ln in current if ln not in gone]
            tmp = path.with_name(path.name + ".tmp")
            tmp.write_text("".join(ln + "\n" for ln in kept), encoding="utf-8")
            os.replace(tmp, path)
    return len(done)


def spool_loop(url: str, token: str, audit_path: pathlib.Path) -> None:
    while True:
        time.sleep(SPOOL_EVERY_S)
        try:
            retry_spool(url, token, audit_path)
        except Exception as exc:  # noqa: BLE001 - the retry thread never dies
            print(f"  hub spool pass failed ({type(exc).__name__})", flush=True)


def start_spool_thread(url: str, token: str, audit_path: pathlib.Path) -> threading.Thread:
    t = threading.Thread(target=spool_loop, args=(url, token, audit_path), daemon=True, name="hub-spool")
    t.start()
    return t


# Silent-channel alarm. A channel that normally posts (3+ messages in the
# last 7 days) and has said nothing for over 24 hours is flagged once per
# silence. State lives in a small JSON next to the audit log.
SILENT_AFTER_S = 24 * 3600
USUAL_WINDOW_S = 7 * 24 * 3600
USUAL_MIN_MESSAGES = 3
SILENCE_EVERY_S = 3600


def send_owner_alert(text: str) -> str:
    """The watchdog's owner path (tools/watchdog.py send_alert): its Telegram bot.

    Needs WATCHDOG_TELEGRAM_BOT_TOKEN and WATCHDOG_TELEGRAM_CHAT_ID in the
    watcher's environment; without them nothing is sent.
    """
    bot, chat = os.environ.get("WATCHDOG_TELEGRAM_BOT_TOKEN", ""), os.environ.get("WATCHDOG_TELEGRAM_CHAT_ID", "")
    if not (bot and chat):
        return "no alert channel configured"
    import urllib.parse
    body = urllib.parse.urlencode({"chat_id": chat, "text": text[:4000]}).encode()
    try:
        req = urllib.request.Request(f"https://api.telegram.org/bot{bot}/sendMessage", data=body)
        with urllib.request.urlopen(req, timeout=10) as resp:
            return "sent" if resp.status == 200 else f"telegram answered HTTP {resp.status}"
    except urllib.error.HTTPError as exc:
        return f"telegram answered HTTP {exc.code}"  # the URL carries the bot token
    except Exception as exc:  # noqa: BLE001
        return f"telegram unreachable ({type(exc).__name__})"


class SilenceTracker:
    def __init__(self, state_path: pathlib.Path, audit_path: pathlib.Path, alert=send_owner_alert):
        self.state_path, self.audit_path, self.alert = state_path, audit_path, alert
        self._lock = threading.Lock()
        try:
            self.state = json.loads(state_path.read_text(encoding="utf-8"))["channels"]
        except (OSError, ValueError, KeyError, TypeError):
            self.state = {}

    def _save(self) -> None:
        try:
            self.state_path.parent.mkdir(parents=True, exist_ok=True)
            tmp = self.state_path.with_name(self.state_path.name + ".tmp")
            tmp.write_text(json.dumps({"channels": self.state}), encoding="utf-8")
            os.replace(tmp, self.state_path)
        except OSError:
            pass

    def record(self, channel_id: int, at: float) -> None:
        with self._lock:
            ch = self.state.setdefault(str(channel_id), {"times": [], "last": 0.0, "alerted_for": 0.0})
            ch["times"] = [t for t in ch["times"] if t > at - USUAL_WINDOW_S] + [at]
            ch["last"] = max(ch["last"], at)
            self._save()

    def check(self, now: float | None = None) -> list[int]:
        """Flag each usually-active channel silent over 24 h, once per silence."""
        now = time.time() if now is None else now
        flagged = []
        with self._lock:
            for cid, ch in self.state.items():
                recent = [t for t in ch["times"] if t > now - USUAL_WINDOW_S]
                silent_s = now - ch["last"]
                if len(recent) < USUAL_MIN_MESSAGES or silent_s <= SILENT_AFTER_S or ch["alerted_for"] == ch["last"]:
                    continue
                ch["alerted_for"] = ch["last"]
                flagged.append((int(cid), silent_s / 3600))
            if flagged:
                self._save()
        for cid, hours in flagged:
            hours = round(hours, 1)
            audit_row(self.audit_path, "channel_silent", channel_id=cid, hours=hours)
            sent = self.alert(f"Watcher: channel {cid} has been silent for {hours} hours.")
            print(f"! channel {cid} silent for {hours} h (alert: {sent})", flush=True)
        return [cid for cid, _ in flagged]


def silence_loop(tracker: SilenceTracker) -> None:
    while True:
        time.sleep(SILENCE_EVERY_S)
        try:
            tracker.check()
        except Exception as exc:  # noqa: BLE001
            print(f"  silence check failed ({type(exc).__name__})", flush=True)


CREDS = pathlib.Path("tools/.telegram_api.json")
SESSION = pathlib.Path("tools/.telegram.session")
CODE_FILE = pathlib.Path("tools/.telegram_code")

# Some channels talk more than they type. The model runs here on the CPU, so
# there is no per-message cost and nothing leaves the machine; "base.en" keeps
# a 20-second note under ten seconds, which matters when the note is about a
# trade that is already on. Set GD_VOICE=0 to turn transcription off.
VOICE_MODEL = os.environ.get("GD_VOICE_MODEL", "base.en")
VOICE_ON = os.environ.get("GD_VOICE", "1") != "0"
_whisper = None


def decode_16k(path: str):
    """The note as 16 kHz mono float32 samples, decoded with PyAV directly.

    faster-whisper 1.2.1 opens files with av.open(..., metadata_errors=...),
    a keyword PyAV 19 removed; an unpinned image then fails every note with
    "open() got an unexpected keyword argument 'metadata_errors'". This
    decoder passes no such keyword, so it works on either side of that change.
    """
    import av
    import numpy as np

    chunks = []
    resampler = av.AudioResampler(format="s16", layout="mono", rate=16000)
    with av.open(path, mode="r") as container:
        stream = container.streams.audio[0]
        for frame in container.decode(stream):
            for out in resampler.resample(frame):
                chunks.append(out.to_ndarray().reshape(-1))
        for out in resampler.resample(None):
            chunks.append(out.to_ndarray().reshape(-1))
    if not chunks:
        return np.zeros(0, dtype=np.float32)
    return np.concatenate(chunks).astype(np.float32) / 32768.0


def transcribe(path: str) -> str:
    """Words from a voice note, or "" if it cannot be read.

    Never raises: a note that will not decode must not take the watcher down
    with it, because the next message might be the one that matters.
    """
    global _whisper
    try:
        from faster_whisper import WhisperModel
        if _whisper is None:
            _whisper = WhisperModel(VOICE_MODEL, device="cpu", compute_type="int8")
        try:
            segments, _ = _whisper.transcribe(path, beam_size=5)
            segments = list(segments)
        except TypeError as exc:
            if "metadata_errors" not in str(exc):
                raise
            segments, _ = _whisper.transcribe(decode_16k(path), beam_size=5)
        return " ".join(seg.text.strip() for seg in segments).strip()
    except Exception as exc:  # noqa: BLE001 - see docstring
        print(f"  voice note could not be transcribed: {type(exc).__name__}: {exc}", flush=True)
        return ""


async def spoken(msg) -> str:
    """Download a voice note and transcribe it, off the event loop."""
    if not VOICE_ON or not (getattr(msg, "voice", None) or getattr(msg, "audio", None)):
        return ""
    tmp = None
    try:
        tmp = await msg.download_media(file=tempfile.gettempdir())
        if not tmp:
            return ""
        return await asyncio.to_thread(transcribe, tmp)
    except Exception as exc:  # noqa: BLE001
        print(f"  voice note could not be fetched: {type(exc).__name__}: {exc}", flush=True)
        return ""
    finally:
        if tmp:
            try:
                os.unlink(tmp)
            except OSError:
                pass


def credentials() -> tuple[int, str]:
    if not CREDS.exists():
        sys.exit(f"no credentials at {CREDS} — run tools/telegram_api_setup.py first")
    raw = json.loads(CREDS.read_text(encoding="utf-8"))
    return int(raw["api_id"]), str(raw["api_hash"])


def wait_for_code(prompt: str) -> str:
    """The login code, read from a file rather than a terminal prompt.

    This runs unattended as often as not, and a blocking `input()` would hang
    a service restart with nobody watching.
    """
    if CODE_FILE.exists():
        CODE_FILE.unlink()
    print(f"\n>>> {prompt}\n>>> write it into {CODE_FILE}\n", flush=True)
    deadline = time.time() + 600
    while time.time() < deadline:
        if CODE_FILE.exists():
            text = CODE_FILE.read_text(encoding="utf-8").strip()
            if text:
                CODE_FILE.unlink()
                return text
        time.sleep(1.0)
    sys.exit("no code arrived within ten minutes")


async def client(catch_up: bool = False):
    from telethon import TelegramClient

    api_id, api_hash = credentials()
    # catch_up asks Telegram for the updates missed while we were away, so a
    # watcher that restarted after a stall recovers the signals from the gap.
    # The engine drops a message id it has already seen, so replays are safe.
    c = TelegramClient(str(SESSION), api_id, api_hash, catch_up=catch_up)
    await c.start(
        code_callback=lambda: wait_for_code("Telegram sent a login code to your Telegram app."),
        password=lambda: wait_for_code("This account has two-step verification. Its password is needed."),
    )
    return c


def is_feed(dialog) -> bool:
    """Channels and groups only: a signal never arrives in a private chat."""
    return bool(getattr(dialog, "is_channel", False) or getattr(dialog, "is_group", False))


async def cmd_channels(args) -> int:
    c = await client()
    print(f"{'id':>16}  {'msgs':>7}  title")
    async for d in c.iter_dialogs():
        if not is_feed(d):
            continue
        # unread_count is cheap; the full count is not, so this is a hint only.
        print(f"{d.id:>16}  {getattr(d, 'unread_count', 0):>7}  {d.name}")
    await c.disconnect()
    return 0


async def cmd_export(args) -> int:
    """Every message from the chosen channels, oldest first, as JSONL.

    Media is skipped: a signal that only exists as a screenshot cannot be
    backtested, and the export would be gigabytes. The record keeps the reply
    and edit fields, because that is how a channel manages a trade after
    posting it.
    """
    out = pathlib.Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    c = await client()
    wanted = {int(x) for x in args.channel} if args.channel else None
    total = 0
    async for d in c.iter_dialogs():
        if not is_feed(d) or (wanted is not None and d.id not in wanted):
            continue
        safe = "".join(ch if ch.isalnum() or ch in "-_" else "_" for ch in d.name)[:60]
        path = out / f"{d.id}_{safe}.jsonl"
        n = 0
        with path.open("w", encoding="utf-8") as fh:
            async for m in c.iter_messages(d.id, reverse=True, limit=args.limit or None):
                text = m.message or ""
                heard = False
                if not text.strip():
                    text = await spoken(m)
                    heard = bool(text.strip())
                    if not heard:
                        continue
                reply_to, topic = reply_fields(m)
                row = {
                    "channel_id": d.id,
                    "channel": d.name,
                    "id": m.id,
                    "date": m.date.isoformat(),
                    "edit_date": m.edit_date.isoformat() if m.edit_date else None,
                    "reply_to": reply_to,
                    "text": text,
                    "voice": heard,
                }
                # Only in a forum group: the topic the post was made in.
                if topic is not None:
                    row["topic"] = topic
                fh.write(json.dumps(row, ensure_ascii=False) + "\n")
                n += 1
        total += n
        print(f"{d.name}: {n} messages -> {path}")
    await c.disconnect()
    print(f"{total} messages exported")
    return 0


async def cmd_watch(args) -> int:
    """Live ingest: every new message, edit and reply, pushed to the engine."""
    from telethon import events

    c = await client(catch_up=True)
    wanted = {int(x) for x in args.channel} if args.channel else None
    url = args.engine.rstrip("/") + "/signals/inbound"

    def post(payload: dict) -> str:
        return deliver_signal(url, args.token, payload, pathlib.Path(args.audit_log))

    # gd-hub, when asked for: a second, independent delivery to the apps' hub.
    hub_url = args.hub.rstrip("/") + "/v1/ingest/telegram" if args.hub else ""
    hub_token = ""
    if hub_url:
        hub_token = pathlib.Path(args.hub_token_file).read_text(encoding="utf-8").strip() if args.hub_token_file else args.hub_token
        if not hub_token:
            sys.exit("--hub needs --hub-token-file (or --hub-token)")
    hub_tasks: set = set()
    audit = pathlib.Path(args.audit_log)
    if hub_url:
        start_spool_thread(hub_url, hub_token, audit)
    tracker = SilenceTracker(audit.parent / "channel_activity.json", audit)
    threading.Thread(target=silence_loop, args=(tracker,), daemon=True, name="silence-check").start()

    def check_in() -> None:
        # Tells the hub the watcher is alive; the hub tells the owner if it goes quiet.
        if not hub_url:
            return
        request = urllib.request.Request(args.hub.rstrip("/") + "/v1/ingest/heartbeat", method="POST",
                                         data=json.dumps({"service": "watcher", "ok": True}).encode("utf-8"))
        request.add_header("content-type", "application/json")
        request.add_header("authorization", f"Bearer {hub_token}")
        try:
            with urllib.request.urlopen(request, timeout=10) as response:
                response.read(1024)
        except Exception as e:  # noqa: BLE001 - a check-in never stops the watcher
            print(f"  hub check-in failed ({type(e).__name__})", flush=True)

    def post_hub(payload: dict) -> None:
        outcome = deliver_hub(hub_url, hub_token, payload, pathlib.Path(args.audit_log))
        print(f"  hub #{payload['message_id']}: {outcome}", flush=True)

    import asyncio
    from datetime import datetime, timezone
    titles: dict[int, str] = {}
    topics = TopicTitles(*telethon_topic_fetchers(c))
    lookups: set = set()

    # Pinned posts go to the hub only for an explicit --channel list: without
    # one there is no set of channels whose rules are worth reading.
    pins: PinWatch | None = None
    if hub_url and wanted:
        from telethon.tl.types import InputMessagesFilterPinned, UpdatePinnedChannelMessages, UpdatePinnedMessages
        pins_url = args.hub.rstrip("/") + PINS_ROUTE

        async def fetch_pins(cid: int):
            if cid not in titles:
                chat = await c.get_entity(cid)
                titles[cid] = getattr(chat, "title", "") or str(cid)
            # messages.Search with the pinned filter: works for channels and
            # forum groups alike, every topic included.
            return titles[cid], await c.get_messages(cid, filter=InputMessagesFilterPinned, limit=PINS_MAX)

        pins = PinWatch(wanted, fetch_pins, lambda payload: deliver_pins(pins_url, hub_token, payload, audit), topics)
        c.add_event_handler(pins.on_update, events.Raw(types=[UpdatePinnedChannelMessages, UpdatePinnedMessages]))

    async def handle(event, edited: bool) -> None:
        received = datetime.now(timezone.utc)
        cid = event.chat_id
        if wanted is not None and cid not in wanted:
            return
        msg = event.message
        if edited and pins is not None:
            pins.edited(cid, msg)
        if topics.notice(cid, msg):
            return
        text = msg.message or ""
        heard = False
        if not text.strip():
            text = await spoken(msg)
            heard = bool(text.strip())
            if not heard:
                return
        # The chat title is looked up once per channel; the lookup is a round
        # trip to Telegram and sat between every message and the engine.
        if cid not in titles:
            chat = await event.get_chat()
            titles[cid] = getattr(chat, "title", "") or str(cid)
        reply_to, topic = reply_fields(msg)
        payload = {
            "channel_id": cid,
            "channel": titles[cid],
            "message_id": msg.id,
            "reply_to": reply_to,
            "edited": edited,
            "at_ms": int(msg.date.timestamp() * 1000),
            "text": text,
            # The engine treats what it hears more carefully than what it reads.
            "voice": heard,
        }
        # Only in a forum group, so a payload from any other channel is the
        # same as it always was. An engine that predates the field ignores it.
        if topic is not None:
            payload["topic_id"] = topic
            title = topics.get(cid, topic)
            if title:
                payload["topic"] = title
            else:
                # Looked up beside the post, never before it: the next post
                # in this topic carries its title.
                task = asyncio.create_task(topics.look_up(cid, topic))
                lookups.add(task)
                task.add_done_callback(lookups.discard)
        if not edited:
            tracker.record(cid, msg.date.timestamp())
        if hub_url:
            # Started beside the engine's post, not awaited by it.
            task = asyncio.create_task(asyncio.to_thread(post_hub, dict(payload)))
            hub_tasks.add(task)
            task.add_done_callback(hub_tasks.discard)
        # Post off the event loop so a slow engine never holds up the next
        # update from Telegram.
        result = await asyncio.to_thread(post, payload)
        posted_at = (msg.edit_date if edited and msg.edit_date else msg.date)
        lag = (received - posted_at).total_seconds() if posted_at else 0.0
        handoff = (datetime.now(timezone.utc) - received).total_seconds()
        print(f"{received.strftime('%H:%M:%S')} -> {titles[cid]} #{msg.id}{' (edit)' if edited else ''}{' (voice)' if heard else ''} "
              f"telegram lag {lag:.1f}s, engine {handoff:.2f}s: {result}", flush=True)

    c.add_event_handler(lambda e: handle(e, False), events.NewMessage())
    c.add_event_handler(lambda e: handle(e, True), events.MessageEdited())

    # The failure that made this necessary: the client stays "connected" but
    # quietly stops delivering updates, and run_until_disconnected never
    # returns, so the watcher sits there receiving nothing and no one knows
    # until a signal is missed. This pings Telegram on a timer; if the link is
    # dead or the ping fails, it disconnects, which ends the wait and lets the
    # launcher restart us — and the restart catches up on what was missed.
    async def watchdog() -> None:
        await asyncio.to_thread(check_in)
        while True:
            await asyncio.sleep(90)
            try:
                if not c.is_connected():
                    print("! telegram link dropped; restarting to catch up", flush=True)
                    await c.disconnect()
                    return
                await asyncio.wait_for(c.get_me(), timeout=30)
                await asyncio.to_thread(check_in)
            except Exception as e:  # noqa: BLE001 - any failure means restart
                print(f"! telegram liveness check failed ({type(e).__name__}); restarting to catch up", flush=True)
                try:
                    await c.disconnect()
                except Exception:  # noqa: BLE001
                    pass
                return

    wd = asyncio.create_task(watchdog())
    pin_pass = asyncio.create_task(pins.run()) if pins is not None else None
    print(f"watching; pushing to {url}", flush=True)
    try:
        await c.run_until_disconnected()
    finally:
        wd.cancel()
        if pin_pass is not None:
            pin_pass.cancel()
    return 0


def main() -> int:
    # Channel names are full of emoji and the Windows console is not, so say
    # so rather than dying halfway through a listing.
    for stream in (sys.stdout, sys.stderr):
        try:
            stream.reconfigure(encoding="utf-8", errors="replace")
        except (AttributeError, ValueError):
            pass
    ap = argparse.ArgumentParser(description=__doc__)
    sub = ap.add_subparsers(dest="cmd", required=True)

    p = sub.add_parser("channels", help="list the channels and groups your account can see")
    p.set_defaults(fn=cmd_channels)

    p = sub.add_parser("export", help="write channel history to JSONL for the backtest")
    p.add_argument("--out", default="data/signals")
    p.add_argument("--channel", nargs="*", default=[], help="channel ids; default is every channel and group")
    p.add_argument("--limit", type=int, default=0, help="most recent N messages only; 0 means all")
    p.set_defaults(fn=cmd_export)

    p = sub.add_parser("watch", help="push new messages to the engine as they arrive")
    p.add_argument("--engine", required=True, help="engine base URL, e.g. http://127.0.0.1:8791")
    p.add_argument("--token", default="")
    p.add_argument("--audit-log", default="logs/telegram-inbound.jsonl",
                   help="private message/outcome journal; never automatically replayed")
    p.add_argument("--channel", nargs="*", default=[], help="channel ids to watch; default is all")
    p.add_argument("--hub", default="", help="gd-hub base URL, e.g. http://127.0.0.1:8795; each message is also sent there")
    p.add_argument("--hub-token-file", default="", help="file holding the hub's ingest token (secrets/hub/ingest.token)")
    p.add_argument("--hub-token", default="", help="the hub's ingest token (prefer --hub-token-file)")
    p.set_defaults(fn=cmd_watch)

    args = ap.parse_args()
    return asyncio.run(args.fn(args))


if __name__ == "__main__":
    sys.exit(main())
