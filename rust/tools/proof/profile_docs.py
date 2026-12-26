import json
import sys
import tempfile
from pathlib import Path
from docs import response


def compare(swift, rust):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "docs/tools").mkdir(parents=True)
        (root / "docs/tools/cli.md").write_text("# Shared CLI Guide\n")
        (root / "shop.loom").write_text('component PriceBadge(item) { Text(shop.price(item)) }\n')
        (root / "shop.md").write_text("# Shop prelude\n\nUse PriceBadge(item) for prices.\n")
        (root / "guide.md").write_text("# Shop guide\n\n## Checkout\n\nAlways show the currency.\n")
        (root / "profile.json").write_text(json.dumps(dict(name="Shop", libraries=["shop.json"], prelude="shop.loom",
                                                           preludeDocs="shop.md", docs=dict(shopguide="guide.md"))))
        for lib, name, params, kind in [("cart", "checkout", [], "action"), ("shop", "price", ["item"], "pure")]:
            function = dict(name=lib + "." + name, parameters=params, optional=0, kind=kind, access="public", summary="Uses item.")
            (root / (lib + ".json")).write_text(json.dumps(dict(name=lib, summary="Sample helpers.", functions=[function])))
        cases = [[], ["cli"], ["cli", "2"], ["unknown"], ["--unknown"], ["--profile"], ["--library"]]
        cases = [args + ["--repo", tmp] for args in cases]
        cases += [["--library", str(root / "absent.json")], ["--profile", str(root / "absent")]]
        topics = ["", "prelude", "reference", "reference 2", "shopguide", "shopguide checkout", "shopguide 2",
                  "shopguide/checkout", "search PriceBadge", "search currency", "grep currency", "library/shop.price",
                  "search shop.price", "missing"]
        cases += [t.split() + ["--profile", tmp] for t in topics]
        for flags in [["--profile", tmp], ["--library", str(root / "cart.json")]]:
            cases += [["libraries", str(i), *flags] for i in range(1, 9)]
            cases += [[*t.split(), *flags] for t in ["libraries", "library/cart.checkout", "search checkout"]]
        total = equal = 0
        for args in cases:
            for flags in [[], ["--json"]]:
                total += 1
                a, b = [response(tool, args + flags) for tool in [swift, rust]]
                if a == b:
                    equal += 1
                else:
                    left, right = [out + err for _, out, err in [a, b]]
                    start = next((i for i, (x, y) in enumerate(zip(left, right)) if x != y), min(len(left), len(right)))
                    print(args + flags, a[0], b[0], start, left[start:start+90], right[start:start+90], flush=True)
        print(f"{equal}/{total} profile docs transcripts equal")
        return total == equal


if __name__ == "__main__":
    sys.exit(not compare(*sys.argv[1:]))
