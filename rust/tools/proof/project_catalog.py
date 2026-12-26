import json
from pathlib import Path
import runpy
import sys


if __name__ == "__main__":
    tools = runpy.run_path(sys.argv[1])["tools"]
    path = Path(__file__).resolve().parents[1] / "resources/project.json"
    path.write_text(json.dumps(tools) + "\n", encoding="utf-8")
