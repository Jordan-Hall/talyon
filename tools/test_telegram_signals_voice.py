"""Voice notes still transcribe when PyAV and faster-whisper disagree."""

import math
import pathlib
import struct
import sys
import tempfile
import unittest
import wave
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import telegram_signals as ts  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent


class OldWhisper:
    """faster-whisper 1.2.1 as it behaves under PyAV 19: a path fails to open."""

    def __init__(self):
        self.calls = []

    def transcribe(self, audio, beam_size=5):
        self.calls.append(audio)
        if isinstance(audio, str):
            raise TypeError("open() got an unexpected keyword argument 'metadata_errors'")
        return iter([SimpleNamespace(text=" buy gold now ")]), None


def tone(path, seconds=0.5, rate=8000):
    with wave.open(path, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(rate)
        w.writeframes(b"".join(struct.pack("<h", int(8000 * math.sin(i / 5))) for i in range(int(rate * seconds))))


class VoiceFallback(unittest.TestCase):
    def test_the_metadata_errors_failure_falls_back_to_our_own_decoder(self):
        fake = OldWhisper()
        with mock.patch.object(ts, "_whisper", fake), mock.patch.object(ts, "decode_16k", return_value=[0.0]) as dec:
            sys.modules.setdefault("faster_whisper", SimpleNamespace(WhisperModel=None))
            self.assertEqual(ts.transcribe("note.ogg"), "buy gold now")
        dec.assert_called_once_with("note.ogg")
        self.assertEqual(fake.calls, ["note.ogg", [0.0]])

    def test_another_type_error_is_not_hidden_as_a_decode_problem(self):
        class Broken:
            def transcribe(self, audio, beam_size=5):
                raise TypeError("something else")
        with mock.patch.object(ts, "_whisper", Broken()), mock.patch.object(ts, "decode_16k") as dec:
            sys.modules.setdefault("faster_whisper", SimpleNamespace(WhisperModel=None))
            self.assertEqual(ts.transcribe("note.ogg"), "")
        dec.assert_not_called()

    def test_decoder_gives_16k_mono_floats(self):
        try:
            import av  # noqa: F401
            import numpy  # noqa: F401
        except ImportError:
            self.skipTest("PyAV is not installed here")
        with tempfile.TemporaryDirectory() as d:
            path = str(pathlib.Path(d) / "tone.wav")
            tone(path)
            samples = ts.decode_16k(path)
        self.assertEqual(str(samples.dtype), "float32")
        self.assertAlmostEqual(len(samples) / 16000, 0.5, delta=0.05)
        self.assertLessEqual(float(abs(samples).max()), 1.0)

    def test_the_watcher_image_pins_pyav_below_19(self):
        text = (ROOT / "deploy" / "watcher" / "Dockerfile").read_text(encoding="utf-8")
        pin = [w for w in text.split() if w.startswith("av==")]
        self.assertEqual(len(pin), 1, "the watcher image must pin av")
        self.assertLess(int(pin[0][4:].split(".")[0]), 19)


if __name__ == "__main__":
    unittest.main()
