import argparse
import json
from pathlib import Path
import subprocess
import tempfile


def compare(swift,rust):
    action=dict(family="test",version=1,summary="",parameters=["h = 32"],sample="",variants=["h: 48"],
                ids=["press"],roles=["button"],events={"open":[0]},sizes={"press":{"height":"h"}})
    missing=dict(family="test",version=1,summary="",parameters=[],sample="")
    catalog=dict(Action=action,Missing=missing)
    button='component Action(h = 32) { Text("Open").frame(height: h).id("press").accessibility(role: "button").onTap { emit("open") } }'
    broken='component Action(h = 32) { Text("Open").frame(height: 32).id("press") }'
    silent=button.split(".onTap")[0]+" }"
    cases=[("Action",catalog,button,None),("",catalog,button,None),("Action",catalog,broken,None),("Action",catalog,silent,silent),
           ("Action",catalog,silent,button),("Primary",dict(version=1,contracts=dict(Primary=dict(action,component="Action"))),button,None),
           ("Unknown",catalog,button,None),("A B",catalog,button,None),("",{},button,None),("",dict(version=2,contracts={}),button,None)]
    cases.extend(("Action",dict(Action=dict(action,**opts)),button,None) for opts in [
        dict(ids=["ok","missing"]),dict(roles=["title"]),dict(events={}),dict(events=dict(open=[1,2])),
        dict(sizes={"press":{"minHeight":"60","maxHeight":"20"}}),dict(sizes={"other":{"height":"60"}}),
        dict(sizes={"press":{"height":"noSuchVar"}}),dict(variants=["h: 8","h: 32","h: 48"])])
    cases.extend(("Action",dict(Action=action),button.replace(".onTap",m),None) for m in [".onHover",".onPress",".onDrag",".onScrub"])
    total=equal=0
    with tempfile.TemporaryDirectory() as tmp:
        root=Path(tmp)
        for i,(selection,contracts,prelude,reference) in enumerate(cases):
            (root/"catalog.json").write_text(json.dumps(contracts))
            (root/"skin.loom").write_text(prelude)
            args=["contract-test","--contracts","catalog.json","--prelude","skin.loom",*selection.split()]
            if reference:
                (root/"ref.loom").write_text(reference)
                args+=["--reference","ref.loom"]
            for flags in ([],["--json"]):
                def run(prog):
                    r=subprocess.run([prog,*args,*flags],capture_output=True,timeout=60,cwd=tmp)
                    return r.returncode,r.stdout,r.stderr
                a,b=map(run,(swift,rust))
                total+=1
                if a==b:
                    equal+=1
                else:
                    print(i,flags,a,b)
    print(f"{equal}/{total} identical contract-test transcripts")
    return equal==total


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("swift")
    p.add_argument("rust")
    raise SystemExit(not compare(**vars(p.parse_args())))
