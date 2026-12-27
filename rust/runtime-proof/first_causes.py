import argparse
from collections import defaultdict
import json
from pathlib import Path
import re


def cause(outcome):
    if outcome["status"] == "different":
        kind = "viewport dimensions" if "swiftSize" in outcome else "RGBA pixel difference"
        return outcome["step"], kind
    message = outcome.get("error", "unknown capture failure")
    match = re.search(r"frame (\d+): ([^\n]+)", message)
    if match:
        kind = match[2].rstrip('"')
        if kind.startswith("picture "):
            kind = "named picture" if not kind.startswith("picture placement:") else "picture placement"
        if kind.startswith("hosted slot "):
            kind = "hosted slot"
        return int(match[1]), kind
    diagnostic = message.split("Error: ")[-1].strip('"')
    if diagnostic.startswith("Rust emitted no frame") or diagnostic.startswith("incomplete Rust pixel stream"):
        diagnostic = "Rust capture without a complete frame"
    return 0, diagnostic


def write_causes(rows, output):
    groups = defaultdict(list)
    for row in rows:
        if row.get("recorded") is False or row["status"] == "equal":
            continue
        issues = [cause(row[s]) for s in ("1", "2") if s in row and row[s]["status"] != "equal"]
        label = min(issues, key=lambda issue: issue[0])[1] if issues else row["error"]
        page = row["page"].split("/out/corpus/")[-1].split("/tree/packages/Loom/")[-1]
        groups[" ".join(label.split())].append(page)
    with output.open("w") as file:
        print("cause\tpages\texamples", file=file)
        for label, pages in sorted(groups.items(), key=lambda item: (-len(item[1]), item[0])):
            print(label, len(pages), " | ".join(sorted(pages)[:3]), sep="\t", file=file)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("results", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    with args.results.open() as rows:
        write_causes(map(json.loads, rows), args.output)
