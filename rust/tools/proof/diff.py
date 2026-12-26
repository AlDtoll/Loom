import argparse
import json
from pathlib import Path
import subprocess
import tempfile


def compare(swift,rust):
    old=dict(id="title",kind="text",frame=[0,0,80,20],text="Old",style=dict(foreground="#101010"))
    new=dict(old,frame=[0.5,0,80,20],style=dict(foreground="#121010"))
    changed=dict(old,frame=[5,0,90,20],text="New",style=dict(foreground="#FF0000"))
    cases=[([old],dict(elements=[new]),[]),([old],[new],["--points","0.5","--color","2"]),
           ([old],[changed],[]),([old,old],[old,changed,old],[]),
           ([old],[dict(old,text=None,label="X",visible=False,role="header",style={"colorFrom":"clear","borderColor":"#ffee0012"})],[]),
           (dict(notTrees=123),[new],[]),([{}],[],[]),([dict(old,more=True)],[new],[]),
           ([dict(old,id=str(i)) for i in range(100)],[],[]),
           ([{"kind":"label","path":"a","frame":[1,2,3,4]}],[{"kind":"label","path":"a","frame":[1,2,3,0]}],[]),
           ([old],[dict(old,style={"foreground":"#101010ff"})],[]),([old],[dict(old,style={"foreground":"#101010f0"})],["--color","14"])]
    cases.extend(([old],[new],[key,n]) for key,values in [("--points",["nan","inf","-1","abc"]),("--color",["-1","0.5"])] for n in values)
    total=equal=0
    with tempfile.TemporaryDirectory() as tmp:
        root=Path(tmp)
        for i,(a,b,args) in enumerate(cases):
            x,y=root/"before.json",root/"after.json"
            x.write_text(json.dumps(a))
            y.write_text(json.dumps(b))
            for flags in ([],["--json"]):
                p,q=[subprocess.run([prog,"diff",x,y,*args,*flags],capture_output=True,timeout=60) for prog in (swift,rust)]
                total+=1
                if (p.stdout,p.stderr,p.returncode)==(q.stdout,q.stderr,q.returncode):
                    equal+=1
                else:
                    print(i,flags,[(r.returncode,r.stdout[:256],r.stderr[:128]) for r in (p,q)])
    print(f"{equal}/{total} identical diff transcripts")
    return equal==total


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("swift")
    p.add_argument("rust")
    raise SystemExit(not compare(**vars(p.parse_args())))
