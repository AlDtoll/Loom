import argparse
from pathlib import Path
import subprocess
import tempfile


def compare(swift,rust):
    base='{"name":"shop","summary":"S","binding":null,"extra":[1],"functions":[{"name":"shop.buy","parameters":["item","count"],"parameterDetails":[{"name":"item","type":"string","nullable":false},{"name":"count","type":"int","nullable":true}],"optional":1,"kind":"action","access":"app","summary":"Buys","permission":"shop.buy","returnType":null,"examples":["shop.buy(1)","x"],"sensitive":"money"}]}'
    changes=[("",""),('"binding":null,',''),('"binding":null','"binding":"Shop"'),('"binding":null','"binding":1')]
    for key,values in [('"optional":1',["1.0","1.5","true","99999999999999999999","01","null"]),
                       ('"nullable":true',["1","null"]),('"summary":"S"',['null',r'"\ud800"','"😀"','"\x01"']),
                       ('"parameters":["item","count"]',['["item",2]','{}']),('"examples":["shop.buy(1)","x"]',['[null]','[]']),
                       ('"functions":[',['[null,','[[],']),('"sensitive":"money"',['7','"cash"','"secrets"'])]:
        changes.extend((key,key.split(":")[0]+":"+v) for v in values)
    changes.extend([('"optional":1,',''),(',"nullable":true',''),('"extra":[1]','"extra":[1,]'),('"extra":[1]','"name":"twice"'),('}]}','}]')])
    count=0
    with tempfile.TemporaryDirectory() as tmp:
        for i,(old,new) in enumerate(changes):
            root=Path(tmp)
            (root/"lib.json").write_text(base.replace(old,new))
            def run(prog):
                file=root/"host/libraries/shop.json"
                file.unlink(missing_ok=True)
                r=subprocess.run([prog,"export-profile","host","--library","lib.json"],capture_output=True,cwd=root)
                return (r.returncode,r.stdout,r.stderr,file.read_bytes() if file.exists() else None)
            a,b=map(run,(swift,rust))
            if a==b:
                count+=1
            else:
                print(i,repr(new),a[0],a[2].decode().strip(),b[0],b[2].decode().strip())
    print(f"{count}/{len(changes)} identical manifest transcripts and files")
    return count==len(changes)


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("swift")
    p.add_argument("rust")
    raise SystemExit(not compare(**vars(p.parse_args())))
