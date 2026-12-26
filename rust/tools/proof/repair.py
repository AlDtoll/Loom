import argparse
import json
import subprocess
import tempfile
from pathlib import Path


def transcript(program, path, source, args):
    path.write_bytes(source)
    result = subprocess.run([program, "check", str(path), *args], capture_output=True, timeout=60)
    return result.returncode, result.stdout, result.stderr, path.read_bytes()


def compare(swift, rust):
    fade = '// é 🙂 日本\nVStack {\n    Text("Saved")\n        .keyframes(opacity: [1, 0], duration: 0.2)\n}\n'
    cases = [fade, fade.replace("\n", "\r\n"), "\ufeff" + fade, fade + 'Text(missing)\n',
             fade.replace(".keyframes", ".opacity(0.5).keyframes"),
             fade.replace("opacity: [1, 0]", "opacity: [1, 0], scale: [1, 0.5]")]
    clock = 'import time\n// 🍋\nstate ticks = 0 from time.tick(1000)\r\nText("a")'
    cases.extend([clock, clock.replace("1000", "1000 /* keep */"), clock.replace("🍋","ticks"), clock.replace(")\r",") // note\r")])
    fixtures = Path(__file__).resolve().parents[2] / "compiler/tests/fixtures/scans.jsonl"
    prefix = "state items = []\nstate others = []\nstate me = 1\nstate open = false\n"
    cases.extend(prefix + json.loads(line)[0] for line in fixtures.read_text().splitlines())
    total = equal = 0
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp).resolve() / "screen.loom"
        for index, case in enumerate(cases):
            for fix in ([], ["--fix"], ["--fix", "--dry-run"]):
                for flags in ([], ["--json"]):
                    args = fix + flags
                    a, b = [transcript(program, path, case.encode(), args) for program in (swift, rust)]
                    total += 1
                    if a == b:
                        equal += 1
                    else:
                        print(index, args, [label for label, x, y in zip(("exit", "stdout", "stderr", "file"), a, b) if x != y])
    print(f"{equal}/{total} repair transcripts and files equal")
    return equal == total


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("swift")
    parser.add_argument("rust")
    args = parser.parse_args()
    raise SystemExit(not compare(args.swift, args.rust))
