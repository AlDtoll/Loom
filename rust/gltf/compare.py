import argparse
import base64
import json
import os
from pathlib import Path
import struct
import subprocess
import time

parser = argparse.ArgumentParser(description="Compare the GLTF container, store and decoded accessors against Swift.")
parser.add_argument("out", type=Path)
parser.add_argument("--seed", type=int, default=403)
parser.add_argument("--iterations",type=int,default=4096)
parser.add_argument("--seconds",type=int)
parser.add_argument("--first",type=int,default=0)
args = parser.parse_args()
out = args.out.resolve()
pkg = Path(__file__).resolve().parent
suffix = ".exe" if os.name=="nt" else ""
swift = out/("swift-reference"+suffix)
rust = out/"target/release/examples"/("buffers_compare"+suffix)
subprocess.run(["cargo","build","-j","6","--release","--manifest-path",pkg/"Cargo.toml","--example","buffers_compare","--target-dir",out/"target"],check=True)
compared = accepted = 0

def compare(rows):
    global compared,accepted
    data = b"\n".join(rows)+b"\n"
    try:
        reference = subprocess.check_output([swift,"buffers"],input=data).splitlines()
        candidate = subprocess.check_output([rust],input=data)
    except subprocess.CalledProcessError:
        (out/"failed-batch.txt").write_bytes(data)
        raise
    if len(reference)!=len(rows)*3:
        raise RuntimeError("incomplete Swift batch")
    offset = 0
    for i,expected in enumerate(reference):
        kind,size = struct.unpack_from("<BQ",candidate,offset)
        offset += 9
        actual = candidate[offset:offset+size]
        tag = 0
        if expected.startswith(b"!"):
            error,_,expected = expected.partition(b" ")
            tag = [b"",b"!notGLTF",b"!malformed",b"!limitExceeded",b"!unsupported"].index(error)
        expected = base64.b64decode(expected,validate=True)
        if actual!=expected or len(actual)!=size or kind!=tag:
            (out/"difference.glb").write_bytes(base64.b64decode(rows[i//3]))
            (out/"swift.bytes").write_bytes(expected)
            (out/"rust.bytes").write_bytes(actual)
            pos = next((k for k,(x,y) in enumerate(zip(actual,expected)) if x!=y),min(len(actual),len(expected)))
            raise SystemExit(f"comparison {compared} differs at byte {pos}, tags {tag} {kind}, saved in {out}")
        offset += size
        compared += 1
        accepted += tag==0
    if offset!=len(candidate):
        raise RuntimeError("extra Rust output")

def fixtures():
    yield from subprocess.check_output([swift,"seeds"]).splitlines()
    for typ in (5120,5121,5122,5123,5124,5125,5126):
        for shape in ("SCALAR","VEC2","VEC3","VEC4","MAT2","MAT3","MAT4"):
            for stride in (0,4,8,12,16,64):
                for normalized in (True,False):
                    b = bytes(range(256))
                    view = dict(buffer=0,byteLength=len(b))
                    if stride:
                        view["byteStride"] = stride
                    a = dict(bufferView=0,componentType=typ,type=shape,count=4,normalized=normalized)
                    value = dict(asset=dict(version="2.0"),buffers=[dict(byteLength=len(b),uri="data:;base64,"+base64.b64encode(b).decode())],bufferViews=[view],accessors=[a])
                    for index in (None,0,2,3,4,250):
                        if index is not None:
                            a["sparse"] = dict(count=2,indices=dict(bufferView=0,componentType=5121,byteOffset=index),values=dict(bufferView=0,byteOffset=5))
                        yield base64.b64encode(json.dumps(value).encode())

batch = []
for row in fixtures():
    batch.append(row)
    if len(batch)==64:
        compare(batch)
        batch = []
if batch:
    compare(batch)
start = last = time.monotonic()
index = args.first
while True:
    count = 32
    if args.seconds is None:
        count = min(count,args.first+args.iterations-index)
        if count<=0:
            break
    elif time.monotonic()-start>=args.seconds:
        break
    rows = subprocess.check_output([swift,str(args.seed),str(index),str(count)]).splitlines()
    if len(rows)!=count:
        raise RuntimeError("incomplete generator batch")
    compare(rows)
    index += count
    now = time.monotonic()
    if now-last>=60:
        print(f"{now-start:.1f}s next {index}, {compared} comparisons",flush=True)
        last = now
print(f"{time.monotonic()-start:.1f}s seed {args.seed} iterations [{args.first}, {index})")
print(f"{compared} comparisons, {accepted} decoded, {compared-accepted} refused, zero differences")
