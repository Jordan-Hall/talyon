"""Tests for the hub retry spool and the silent-channel alarm (no network)."""

import io
import json
import pathlib
import sys
import tempfile
import time
import unittest
import urllib.error
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import telegram_signals as ts  # noqa: E402

PAYLOAD = {"channel_id": -100123, "message_id": 7, "text": "buy gold"}


def http_error(code):
    return urllib.error.HTTPError("http://hub/x", code, "err", {}, io.BytesIO(b""))


class FakeResponse:
    def __init__(self, body=b'{"outcome": "ok"}'):
        self.body = body

    def read(self, n=-1):
        return self.body

    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False


def rows(path):
    return [json.loads(x) for x in path.read_text(encoding="utf-8").splitlines() if x.strip()]


class SpoolTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.audit = pathlib.Path(self.tmp.name) / "audit.jsonl"
        self.spool = ts.spool_path(self.audit)

    def deliver(self, effect):
        with mock.patch.object(ts.urllib.request, "urlopen", side_effect=effect):
            return ts.deliver_hub("http://hub/v1", "tok", dict(PAYLOAD), self.audit)

    def test_503_spools(self):
        out = self.deliver(http_error(503))
        self.assertIn("spooled", out)
        self.assertEqual(len(rows(self.spool)), 1)

    def test_connection_error_spools(self):
        self.deliver(urllib.error.URLError("refused"))
        self.assertEqual(len(rows(self.spool)), 1)

    def test_400_does_not_spool(self):
        out = self.deliver(http_error(400))
        self.assertNotIn("spooled", out)
        self.assertFalse(self.spool.exists())

    def test_success_does_not_spool(self):
        self.deliver([FakeResponse()])
        self.assertFalse(self.spool.exists())

    def test_retry_clears_success_and_keeps_failure(self):
        ts.spool_append(self.audit, dict(PAYLOAD, message_id=1))
        ts.spool_append(self.audit, dict(PAYLOAD, message_id=2))
        with mock.patch.object(ts.urllib.request, "urlopen", side_effect=[FakeResponse(), http_error(502)]):
            ts.retry_spool("http://hub/v1", "tok", self.audit)
        left = rows(self.spool)
        self.assertEqual([r["payload"]["message_id"] for r in left], [2])
        self.assertFalse(self.spool.with_name(self.spool.name + ".tmp").exists())

    def test_retry_drops_4xx(self):
        ts.spool_append(self.audit, dict(PAYLOAD))
        with mock.patch.object(ts.urllib.request, "urlopen", side_effect=http_error(422)):
            ts.retry_spool("http://hub/v1", "tok", self.audit)
        self.assertEqual(rows(self.spool), [])

    def test_old_item_dropped_with_audit_row(self):
        ts.spool_append(self.audit, dict(PAYLOAD), now=time.time() - 16 * 60)
        with mock.patch.object(ts.urllib.request, "urlopen") as op:
            ts.retry_spool("http://hub/v1", "tok", self.audit)
            op.assert_not_called()
        self.assertEqual(rows(self.spool), [])
        self.assertEqual(rows(self.audit)[-1]["outcome"], "dropped_after_15m")


class SilenceTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        d = pathlib.Path(self.tmp.name)
        self.audit = d / "audit.jsonl"
        self.alerts = []
        self.tracker = ts.SilenceTracker(d / "activity.json", self.audit, alert=self.alerts.append)
        self.now = 1_800_000_000.0

    def test_fires_once_for_silent_usual_channel(self):
        for h in (60, 50, 25):
            self.tracker.record(1, self.now - h * 3600)
        self.assertEqual(self.tracker.check(self.now), [1])
        self.assertEqual(self.tracker.check(self.now + 3600), [])
        self.assertEqual(len(self.alerts), 1)
        row = [r for r in rows(self.audit) if r["event"] == "channel_silent"]
        self.assertEqual(len(row), 1)
        self.assertEqual(row[0]["channel_id"], 1)
        self.assertGreater(row[0]["hours"], 24)

    def test_new_silence_alerts_again_and_state_persists(self):
        for h in (60, 50, 25):
            self.tracker.record(1, self.now - h * 3600)
        self.tracker.check(self.now)
        again = ts.SilenceTracker(self.tracker.state_path, self.audit, alert=self.alerts.append)
        self.assertEqual(again.check(self.now + 3600), [])
        again.record(1, self.now + 3600)
        self.assertEqual(again.check(self.now + 3600 + 25 * 3600), [1])

    def test_quiet_channel_with_few_messages_ignored(self):
        self.tracker.record(2, self.now - 60 * 3600)
        self.tracker.record(2, self.now - 25 * 3600)
        self.assertEqual(self.tracker.check(self.now), [])
        self.assertEqual(self.alerts, [])

    def test_recently_active_channel_ignored(self):
        for h in (30, 20, 1):
            self.tracker.record(3, self.now - h * 3600)
        self.assertEqual(self.tracker.check(self.now), [])


class TopicTitlesTest(unittest.TestCase):
    """Forum topic titles: learnt in the background, never waited for."""

    FORUM = -1001000000001

    def run_async(self, coro):
        import asyncio
        return asyncio.run(coro)

    def test_a_group_is_listed_once_and_a_missing_topic_asked_for_once(self):
        calls = []

        async def fetch_all(chat):
            calls.append(("all", chat))
            return {6: "ONYX", 5: "MAPLE", 7: "  "}

        async def fetch_some(chat, topics):
            calls.append(("some", tuple(topics)))
            return {9: "NEW TRADER"} if topics == [9] else {}

        t = ts.TopicTitles(fetch_all, fetch_some)
        self.assertIsNone(t.get(self.FORUM, 6))
        self.run_async(t.look_up(self.FORUM, 6))
        self.assertEqual(t.get(self.FORUM, 6), "ONYX")
        self.assertEqual(t.get(self.FORUM, 5), "MAPLE")
        self.assertIsNone(t.get(self.FORUM, None))
        self.run_async(t.look_up(self.FORUM, 9))
        self.run_async(t.look_up(self.FORUM, 7))
        self.run_async(t.look_up(self.FORUM, 7))
        self.assertEqual(t.get(self.FORUM, 9), "NEW TRADER")
        self.assertIsNone(t.get(self.FORUM, 7), "a blank title stays unknown")
        self.assertEqual(calls, [("all", self.FORUM), ("some", (9,)), ("some", (7,))])

    def test_a_failed_lookup_leaves_the_title_unknown(self):
        async def broken(*_):
            raise RuntimeError("telegram down")

        t = ts.TopicTitles(broken, broken)
        with mock.patch("builtins.print"):
            self.run_async(t.look_up(self.FORUM, 6))
        self.assertIsNone(t.get(self.FORUM, 6))

    def test_a_topic_created_or_renamed_is_learnt_from_its_notice(self):
        from types import SimpleNamespace as NS

        class MessageActionTopicCreate(NS):
            pass

        class MessageActionTopicEdit(NS):
            pass

        t = ts.TopicTitles()
        created = NS(id=1301, action=MessageActionTopicCreate(title="GARNET"), reply_to=None)
        self.assertTrue(t.notice(self.FORUM, created))
        self.assertEqual(t.get(self.FORUM, 1301), "GARNET")
        renamed = NS(id=5000, action=MessageActionTopicEdit(title="GARNET (Limit trades)"),
                     reply_to=NS(reply_to_msg_id=1301, reply_to_top_id=None, forum_topic=True))
        self.assertTrue(t.notice(self.FORUM, renamed))
        self.assertEqual(t.get(self.FORUM, 1301), "GARNET (Limit trades)")
        closed = NS(id=5001, action=MessageActionTopicEdit(title=None, closed=True),
                    reply_to=NS(reply_to_msg_id=1301, reply_to_top_id=None, forum_topic=True))
        self.assertTrue(t.notice(self.FORUM, closed))
        self.assertEqual(t.get(self.FORUM, 1301), "GARNET (Limit trades)")
        self.assertFalse(t.notice(self.FORUM, NS(id=1, action=None, reply_to=None)))


if __name__ == "__main__":
    unittest.main()
