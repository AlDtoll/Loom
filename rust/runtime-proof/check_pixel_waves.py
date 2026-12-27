from pathlib import Path
import sys

from check_pixel_exits import replay_exit


def check(swift, native):
    for name, parameters in [
        ("wave", "seed: 1, rest: 24, animated: false"),
        ("disc", "seed: 1, disc: 52"),
        ("flat bar", "seed: 1, rest: 24, flat: true"),
        ("flat disc", "seed: 1, disc: 48, flat: true"),
        ("unseeded", "disc: 52"),
    ]:
        replay_exit(swift, native, name, '''
state level = 0.3
on hide() { level = 1.2 }
ZStack {
    Rect().fill("#242424").frame(width: 142, height: 72)
    GlassWave(level: level, colors: ["#f03060", "#9050ff"], ''' + parameters + ''').frame(width: 120, height: 68).opacity(0.8)
}.frame(width: 160, height: 80)
''')


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
