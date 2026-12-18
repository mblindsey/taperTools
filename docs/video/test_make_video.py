"""Tests for the video tools that need none of their packages (CI runs
them on every pull request, docs-only ones included):

    python3 -m unittest discover -s docs/video -p 'test_*.py'
"""

import tempfile
import unittest
from pathlib import Path

import make_video as mv
from lexicon import shn_cycle, speak


class Lexicon(unittest.TestCase):
    def test_shn_alternates_within_a_video(self):
        self.assertEqual(speak("An SHN and a SHN.", shn_cycle()), "A shin and a shorten.")

    def test_shn_restarts_with_each_video(self):
        lines = ["Convert the SHN.", "Then the next SHN.", "And the SHNs."]
        first = [speak(line, shn) for shn in [shn_cycle()] for line in lines]
        second = [speak(line, shn) for shn in [shn_cycle()] for line in lines]
        self.assertEqual(first, second)
        self.assertEqual(first, ["Convert the shin.", "Then the next shorten.", "And the shins."])

    def test_jargon(self):
        self.assertEqual(
            speak("WAVs, FLACs, .ffp, 48 kHz, shntool, TaperBench"),
            "waves, flacks, FFP, 48 kilohertz, shin tool, Taper Bench",
        )

    def test_extensions_after_a_name(self):
        self.assertEqual(speak("Open show.ffp and gd77.flac16.md5."), "Open show FFP and gd77.flac16 MD5.")
        self.assertEqual(speak("An .st5 or .sfv file."), "An ST5 or SFV file.")

    def test_forms_the_scripts_use(self):
        self.assertEqual(
            speak("One SBE, SBEs, DATs, EQs, MP3s, SACDs, an SACD, DSDIFF, iXML, NoSBD."),
            "One S-B-E, S-B-Es, dats, E-Qs, M-P-threes, S-A-C-Ds, an S-A-C-D, D-S-D-I-F-F, i-X-M-L, no S-B-D.",
        )
        self.assertEqual(speak("-1 dBTP, -14 dBFS"), "-1 decibels true peak, -14 decibels full scale")


class Captions(unittest.TestCase):
    def test_sentences(self):
        self.assertEqual(mv.sentences("A. B! C? D"), ["A.", "B!", "C?", "D"])
        self.assertEqual(mv.sentences("Use 44.1 kHz.  Then  stop."), ["Use 44.1 kHz.", "Then stop."])

    def test_srt_time(self):
        self.assertEqual(mv.srt_time(3661.2345), "01:01:01,234")
        self.assertEqual(mv.srt_time(0.0005), "00:00:00,000")
        self.assertEqual(mv.srt_time(59.9996), "00:01:00,000")

    def test_clip_key_names_the_model(self):
        key = mv.clip_key("Hello.")
        saved = dict(mv.MODEL_FILES)
        try:
            mv.MODEL_FILES["kokoro-v1.0.onnx"] = "0" * 64
            self.assertNotEqual(mv.clip_key("Hello."), key)
        finally:
            mv.MODEL_FILES.update(saved)


class Timeline(unittest.TestCase):
    def test_pictures_share_their_beat(self):
        beats = [{"show": ["a", "b!"]}, {"show": ["title"]}]
        shots = {"a": (1.0, 2.0, False), "b": (3.0, 4.0, False)}
        slots = mv.timeline(beats, [(0.0, 4.0), (4.0, 2.0)], shots)
        self.assertEqual(
            slots,
            [(0.0, 2.0, "a", (1.0, 2.0, False), False), (2.0, 4.0, "b", (3.0, 4.0, False), True),
             (4.0, 6.0, "title", None, False)],
        )


class Inputs(unittest.TestCase):
    def test_read_inputs(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            self.assertEqual(mv.read_inputs(d), {})
            h = "ab" * 32
            (d / mv.INPUTS).write_text(f"{h} g1-overview\n\n{h} a name with spaces\n")
            self.assertEqual(mv.read_inputs(d), {"g1-overview": h, "a name with spaces": h})
            (d / mv.INPUTS).write_text(f"{h[:-1]} short\n")
            with self.assertRaises(SystemExit):
                mv.read_inputs(d)


class Outputs(unittest.TestCase):
    def test_a_failed_video_leaves_nothing_behind(self):
        with tempfile.TemporaryDirectory() as d:
            work = Path(d)

            def write(into):
                for f in mv.outputs("v")[1:]:
                    (into / f).write_text("x")
                (into / "v.mp4").write_bytes(b"half a video")
                raise RuntimeError("ffmpeg died")

            with self.assertRaises(RuntimeError):
                mv.write_outputs(work, "v", write)
            self.assertEqual(list(work.iterdir()), [])

    def test_a_finished_video_is_moved_into_place(self):
        with tempfile.TemporaryDirectory() as d:
            work = Path(d)
            mv.write_outputs(work, "v", lambda into: [(into / f).write_text(f) for f in mv.outputs("v")])
            self.assertEqual(sorted(p.name for p in work.iterdir()), sorted(mv.outputs("v")))


if __name__ == "__main__":
    unittest.main()
