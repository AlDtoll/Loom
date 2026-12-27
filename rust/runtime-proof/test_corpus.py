import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from corpus import prepare_fixture, uses_telegram


class GalleryProfile(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.profile = self.root / "telegram/profile"
        self.profile.mkdir(parents=True)
        self.page = self.root / "generated/gallery/demo/page.loom"
        self.bundle = self.root / "bundles/1"
        self.bundle.mkdir(parents=True)

    def test_replay_uses_the_host_that_supplied_the_missing_component(self):
        for symbol in (b"library ui", b"view Switch"):
            failure = subprocess.CalledProcessError(1, [], stderr=b"1:8: unknown " + symbol)
            env = {}
            with patch("corpus.subprocess.run", side_effect=[failure, None]) as run:
                prepare_fixture("recorder", self.page, self.bundle, env, self.root)
                self.assertEqual(run.call_count, 2)
            self.assertEqual(env["LOOM_PROOF_PROFILE"], str(self.profile))
            self.assertTrue(uses_telegram(self.page, self.bundle, self.profile))
            with patch("corpus.subprocess.run") as run:
                prepare_fixture("recorder", self.page, self.bundle, {}, self.root)
                self.assertEqual(run.call_count, 1)
            self.assertFalse(uses_telegram(self.page, self.bundle, self.profile))

    def test_compiler_errors_still_stop_recording(self):
        missing = subprocess.CalledProcessError(1, [], stderr=b"1:8: unknown library ui")
        invalid = subprocess.CalledProcessError(1, [], stderr=b"4:2: unknown name a")
        for source, errors in [(self.page, [invalid]), (self.page, [missing, invalid]),
                               (self.root / "other.loom", [missing])]:
            with patch("corpus.subprocess.run", side_effect=errors) as run:
                with self.assertRaises(subprocess.CalledProcessError) as raised:
                    prepare_fixture("recorder", source, self.bundle, {}, self.root)
                self.assertIs(raised.exception, errors[-1])
                self.assertEqual(run.call_count, len(errors))
            self.assertFalse(uses_telegram(source, self.bundle, self.profile))
