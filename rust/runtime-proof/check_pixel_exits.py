import json
from pathlib import Path
import subprocess
import sys
import tempfile

from pixels import page
from replay import prepare


def check(swift, native):
    replay_exit(swift, native, "", '.transition("fade/0.2/linear|fade/0.2/linear")')
    replay_exit(swift, native, "meta structuralAnimation = 0.2", "")


def replay_exit(swift, native, header, transition):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        source = root / "exit.loom"
        source.write_text(header + '''
state visible = true
on hide() { visible = false }

ZStack {
    Rect().fill("#242424").frame(width: 120, height: 60)
    if visible {
        ZStack {
            Rect().fill("#cc6633").frame(width: 50, height: 24)
            Rect().fill("#003399").frame(width: 20, height: 10)
        }.frame(width: 50, height: 24)''' + transition + '''
    }
}.frame(width: 160, height: 80)
''')
        source.with_suffix(".mock.json").write_text(json.dumps(dict(
            width=160, height=80,
            actions=[{"advance": 300}, {"handle": {"name": "hide", "args": []}},
                     {"advance": 50}, {"advance": 100}, {"advance": 150}, {"advance": 200}])))
        bundle = root / "0"
        subprocess.run([swift, "prepare", source, bundle], check=True)
        row = dict(bundle=str(bundle), page=str(source), recorded=True)
        folder = root / "projection/0"
        folder.mkdir(parents=True)
        prepare(swift, row, folder, root / "telegram/profile")
        results = page(row, swift, native, 60, root)
        for scale in ("1", "2"):
            frame = results[scale]
            if (frame["status"] != "equal" or frame.get("unboundMedia")
                    or frame["nonuniformFrames"] != frame["steps"] or frame["steps"] < 7):
                raise ValueError(f"departing group {header or transition} at {scale}x: {frame}")


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
