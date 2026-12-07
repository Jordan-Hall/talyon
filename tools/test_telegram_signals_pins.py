"""Tests for sending each channel's pinned posts to the hub (no network, no Telegram)."""

import asyncio
import importlib.util
import io
import json
import pathlib
import sys
import tempfile
import unittest
import urllib.error
from datetime import datetime, timezone
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import telegram_signals as ts  # noqa: E402

AT = datetime(2026, 11, 24, 9, 0, tzinfo=timezone.utc)
AT_MS = int(AT.timestamp() * 1000)
CID = -1001000000001


def msg(mid, text, reply_to=None, pinned=False):
    return SimpleNamespace(id=mid, message=text, date=AT, reply_to=reply_to, pinned=pinned)


def in_topic(mid, text, topic):
    # A post inside a forum topic: the topic id rides on reply_to_top_id.
    head = SimpleNamespace(reply_to_msg_id=topic, reply_to_top_id=topic, forum_topic=True)
    return msg(mid, text, reply_to=head)


def http_error(code):
    return urllib.error.HTTPError("http://hub/x", code, "err", {}, io.BytesIO(b""))


class FakeResponse:
    def __init__(self, body):
        self.body = body

    def read(self, n=-1):
        return self.body

    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False


def rows(path):
    return [json.loads(x) for x in path.read_text(encoding="utf-8").splitlines() if x.strip()]


class PayloadTests(unittest.TestCase):
    def test_a_plain_channel_pin_has_no_topic(self):
        p = ts.pins_payload(CID, "SIGNAL FORUM", [msg(10, "Stop 100 pips")])
        self.assertEqual(p, {"channel_id": CID, "channel": "SIGNAL FORUM",
                             "pins": [{"message_id": 10, "text": "Stop 100 pips", "at_ms": AT_MS}]})

    def test_a_forum_topic_pin_carries_topic_id_and_title(self):
        p = ts.pins_payload(CID, "SIGNAL FORUM", [in_topic(7402, "How to take the trade", 7401)],
                            title_of={7401: "CEDAR ROOM"}.get)
        self.assertEqual(p["pins"], [{"message_id": 7402, "text": "How to take the trade", "at_ms": AT_MS,
                                      "topic_id": 7401, "topic": "CEDAR ROOM"}])

    def test_an_unknown_topic_title_is_left_out(self):
        p = ts.pins_payload(CID, "C", [in_topic(7402, "rules", 7401)])
        self.assertEqual(p["pins"][0]["topic_id"], 7401)
        self.assertNotIn("topic", p["pins"][0])

    def test_media_only_and_empty_pins_are_skipped(self):
        photo = SimpleNamespace(id=11, message="", date=AT, reply_to=None, media=object())
        service = SimpleNamespace(id=12, date=AT, reply_to=None)  # no text attribute at all
        blank = msg(13, "   \n")
        p = ts.pins_payload(CID, "C", [photo, service, blank, msg(14, "rules")])
        self.assertEqual([x["message_id"] for x in p["pins"]], [14])

    def test_no_pins_still_sends_an_empty_set(self):
        # The set replaces the hub's copy, so an unpinned post disappears.
        self.assertEqual(ts.pins_payload(CID, "C", [])["pins"], [])

    def test_an_over_long_text_is_cut_to_16_kib_on_a_character_boundary(self):
        text = "é" * 10000  # 20000 bytes of UTF-8
        entry = ts.pin_entry(msg(1, text))
        self.assertLessEqual(len(entry["text"].encode("utf-8")), ts.PIN_TEXT_MAX)
        self.assertEqual(entry["text"], "é" * (ts.PIN_TEXT_MAX // 2))
        self.assertEqual(ts.cap_utf8("short"), "short")

    def test_at_most_50_pins(self):
        p = ts.pins_payload(CID, "C", [msg(i, f"rule {i}") for i in range(1, 80)])
        self.assertEqual(len(p["pins"]), ts.PINS_MAX)


class UpdateTests(unittest.TestCase):
    def test_pin_change_updates_name_their_chat(self):
        UpdatePinnedChannelMessages = type("UpdatePinnedChannelMessages", (), {})
        UpdatePinnedMessages = type("UpdatePinnedMessages", (), {})
        PeerChannel = type("PeerChannel", (), {})
        PeerChat = type("PeerChat", (), {})
        u = UpdatePinnedChannelMessages()
        u.channel_id = 1000000001
        self.assertEqual(ts.pinned_update_chat(u), CID)
        peer = PeerChannel()
        peer.channel_id = 1000000001
        u2 = UpdatePinnedMessages()
        u2.peer = peer
        self.assertEqual(ts.pinned_update_chat(u2), CID)
        chat = PeerChat()
        chat.chat_id = 42
        u2.peer = chat
        self.assertEqual(ts.pinned_update_chat(u2), -42)
        self.assertIsNone(ts.pinned_update_chat(SimpleNamespace()))

    @unittest.skipUnless(importlib.util.find_spec("telethon"), "telethon not installed")
    def test_marked_ids_match_telethon(self):
        from telethon import utils
        from telethon.tl.types import PeerChannel, PeerChat, PeerUser
        for peer in (PeerChannel(1000000001), PeerChat(42), PeerUser(7)):
            self.assertEqual(ts.marked_peer_id(peer), utils.get_peer_id(peer))


class DeliverTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.audit = pathlib.Path(self.tmp.name) / "audit.jsonl"
        self.payload = ts.pins_payload(CID, "C", [msg(1, "rules")])

    def tearDown(self):
        self.tmp.cleanup()

    def test_stored_answer_is_audited(self):
        with mock.patch("urllib.request.urlopen", return_value=FakeResponse(b'{"ok": true, "stored": 1}')) as op:
            out = ts.deliver_pins("http://hub" + ts.PINS_ROUTE, "tok", self.payload, self.audit)
        self.assertEqual(out, "stored 1")
        request = op.call_args[0][0]
        self.assertEqual(request.full_url, "http://hub/v1/ingest/telegram/pins")
        self.assertEqual(request.get_header("Authorization"), "Bearer tok")
        self.assertEqual(op.call_args[1]["timeout"], 10)
        self.assertEqual(json.loads(request.data), self.payload)
        self.assertEqual(rows(self.audit)[-1]["event"], "pins_sent")
        self.assertEqual(rows(self.audit)[-1]["outcome"], "stored 1")

    def test_failures_never_raise(self):
        for err, want in ((http_error(503), "failed (http_503)"), (http_error(401), "failed (http_401)"),
                          (OSError("down"), "failed (OSError)")):
            with mock.patch("urllib.request.urlopen", side_effect=err):
                self.assertEqual(ts.deliver_pins("http://hub/x", "t", self.payload, self.audit), want)
        with mock.patch("urllib.request.urlopen", return_value=FakeResponse(b"[]")):
            self.assertEqual(ts.deliver_pins("http://hub/x", "t", self.payload, self.audit),
                             "failed (unrecognised answer)")


class PinWatchTests(unittest.TestCase):
    def make(self, pinned, topics=None, debounce=0.01):
        sent, fetched = [], []

        async def fetch(cid):
            fetched.append(cid)
            return "SIGNAL FORUM", list(pinned)

        def send(payload):
            sent.append(payload)
            return "stored %d" % len(payload["pins"])

        return ts.PinWatch({CID}, fetch, send, topics, debounce=debounce), sent, fetched

    def test_refresh_sends_and_remembers_every_pinned_id(self):
        photo = SimpleNamespace(id=11, message="", date=AT, reply_to=None)
        w, sent, _ = self.make([msg(10, "rules"), photo])
        self.assertEqual(asyncio.run(w.refresh(CID)), "stored 1")
        self.assertEqual(w.known[CID], {10, 11})
        self.assertEqual(sent[0]["pins"][0]["message_id"], 10)

    def test_a_missing_topic_title_is_looked_up_first(self):
        async def fetch_all(cid):
            return {7401: "CEDAR ROOM"}

        w, sent, _ = self.make([in_topic(7402, "rules", 7401)], topics=ts.TopicTitles(fetch_all, None))
        asyncio.run(w.refresh(CID))
        self.assertEqual(sent[0]["pins"][0]["topic"], "CEDAR ROOM")

    def test_a_failing_title_lookup_still_sends(self):
        async def fetch_all(cid):
            raise RuntimeError("no")

        w, sent, _ = self.make([in_topic(7402, "rules", 7401)], topics=ts.TopicTitles(fetch_all, None))
        asyncio.run(w.refresh(CID))
        self.assertNotIn("topic", sent[0]["pins"][0])

    def test_a_failing_fetch_sends_nothing(self):
        async def fetch(cid):
            raise ConnectionError("telegram")

        w = ts.PinWatch({CID}, fetch, lambda p: self.fail("sent"))
        self.assertIsNone(asyncio.run(w.refresh(CID)))

    def test_an_unexpected_error_does_not_end_the_passes(self):
        class Broken:
            @property
            def id(self):
                raise ValueError("bad message")

        calls = []

        async def fetch(cid):
            calls.append(cid)
            if len(calls) == 1:
                return "C", [Broken()]
            return "C", [msg(1, "rules")]

        w = ts.PinWatch({CID}, fetch, lambda p: "stored %d" % len(p["pins"]))

        async def go():
            self.assertIsNone(await w.safe_refresh(CID))
            self.assertEqual(await w.safe_refresh(CID), "stored 1")

        asyncio.run(go())

    def test_a_raising_send_does_not_escape(self):
        async def fetch(cid):
            return "C", [msg(1, "rules")]

        def send(payload):
            raise RuntimeError("boom")

        self.assertEqual(asyncio.run(ts.PinWatch({CID}, fetch, send).refresh(CID)), "failed (RuntimeError)")

    def test_a_burst_of_pin_changes_sends_once(self):
        w, sent, _ = self.make([msg(10, "rules")], debounce=0.05)
        Update = type("UpdatePinnedChannelMessages", (), {})
        u = Update()
        u.channel_id = 1000000001

        async def burst():
            for _ in range(5):
                await w.on_update(u)
            await asyncio.sleep(0.2)

        asyncio.run(burst())
        self.assertEqual(len(sent), 1)

    def test_an_unwatched_channel_is_ignored(self):
        w, sent, _ = self.make([msg(10, "rules")])

        async def go():
            self.assertFalse(w.poke(-100999))
            await asyncio.sleep(0.05)

        asyncio.run(go())
        self.assertEqual(sent, [])

    def test_editing_a_known_pin_resends_but_other_edits_do_not(self):
        w, sent, _ = self.make([msg(10, "rules")])

        async def go():
            await w.refresh(CID)
            self.assertFalse(w.edited(CID, msg(99, "a signal")))
            self.assertTrue(w.edited(CID, msg(10, "rules, edited")))
            self.assertTrue(w.edited(CID, msg(77, "newly pinned", pinned=True)))
            await asyncio.sleep(0.1)

        asyncio.run(go())
        self.assertEqual(len(sent), 2)  # the start-up refresh, then one debounced resend


if __name__ == "__main__":
    unittest.main()
