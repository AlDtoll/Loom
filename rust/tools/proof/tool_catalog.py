import argparse
import json
from pathlib import Path
import subprocess


def catalog(swift):
    tools = json.loads(subprocess.check_output([swift,"tools"]))
    result = []
    for tool in tools:
        schema = tool["input_schema"]
        result.append(dict(name=tool["name"], description=tool["description"],
                           parameters=[[key,v["type"],v["description"]] for key,v in schema["properties"].items()],
                           required=schema["required"]))
    return result


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("swift")
    path=Path(__file__).resolve().parent.parent/"resources"/"agent.json"
    path.write_text(json.dumps(catalog(p.parse_args().swift),indent=2,ensure_ascii=False)+"\n")
