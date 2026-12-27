import json
from pathlib import Path
import tempfile
import unittest

from named_media import discover, lookup, media_files


class NamedMediaTests(unittest.TestCase):
    def test_nearest_authored_manifest_exact_and_longest_prefix(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            page = root / "child" / "page.loom"
            page.parent.mkdir()
            page.touch()
            for parent in [root, page.parent]:
                media = parent / "media"
                media.mkdir()
                (media / "media.json").write_text(json.dumps({"photo:*": "album.png", "photo:4*": "group.png", "photo:42": "actual.png"}))
            files = media_files(discover(page))
            self.assertEqual(lookup("photo:42", files), media / "actual.png")
            self.assertEqual(lookup("photo:41", files), media / "group.png")
            self.assertEqual(lookup("photo:99", files), media / "album.png")
            self.assertIsNone(lookup("peer:42", files))

    def test_manifest_cannot_name_an_external_image(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "media.json"
            path.write_text('{"peer:1":"../other.png"}')
            with self.assertRaises(ValueError):
                media_files(path)


if __name__ == "__main__":
    unittest.main()
