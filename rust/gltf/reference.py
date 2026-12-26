import argparse
import os
from pathlib import Path
import subprocess
import sys

parser = argparse.ArgumentParser()
parser.add_argument("out", type=Path)
parser.add_argument("--swift-tree", type=Path, default=Path(__file__).resolve().parents[2])
parser.add_argument("--target")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(exist_ok=True, parents=True)
src = args.swift_tree.resolve()/"Sources"
fuzz = (src/"LoomFuzz/Fuzz.swift").read_text()
gltf = (src/"LoomFuzz/FuzzGLTF.swift").read_text()
rng = fuzz[fuzz.index("public struct LoomFuzzRng"):fuzz.index("public enum LoomFuzz")]
mutate = fuzz[fuzz.index("    static let extremeU32"):fuzz.index("    static func mutateModelPayload")]
corpus = gltf[gltf.index("    static let gltfCorpus:"):gltf.index("    static func executeGLTF")]
demo = src/"Loom3D/Portable"
robot = (demo/"DemoGLTF3D.swift").read_text().replace("import LoomUI","")
types = (demo/"Math3D.swift").read_text().split("enum M3D")[0]
driver = "import LoomWireBytes\nimport LoomModelPayload\n"+types+robot+rng+"enum LoomFuzz {\n"+mutate+corpus+"}\n"+r"""
let args = CommandLine.arguments
if args.count == 4 {
    for i in Int(args[2])!..<(Int(args[2])!+Int(args[3])!) {
        var rng = LoomFuzzRng(seed:UInt64(args[1])!,iteration:i)
        print(LoomFuzz.mutateGLTF(&rng).base64EncodedString())
    }
} else if args.count == 2 && args[1] == "seeds" {
    for data in LoomFuzz.gltfCorpus { print(data.base64EncodedString()) }
} else {
    while let line = readLine() {
        let data = Data(base64Encoded:line)!
        for options in [GLTFImportOptions.untrusted,.plugin,.standard] {
            do {
                if args.count == 2 && args[1] == "buffers" {
                    guard data.count <= options.limits.maxFileSize else {
                        throw GLTFError.limitExceeded("file is larger than \(options.limits.maxFileSize) bytes")
                    }
                    let c = try GLTFContainer(data, options:options)
                    let store = try GLTFStore(json:c.json, bin:c.bin, options:options)
                    var fields = Data()
                    func word(_ v:UInt32) {
                        for shift in stride(from:0,to:32,by:8) { fields.append(UInt8(truncatingIfNeeded:v >> shift)) }
                    }
                    word(UInt32(store.views.count))
                    word(UInt32(store.accessors.count))
                    var remaining = 65536
                    for (i,a) in store.accessors.enumerated() {
                        word(UInt32(a.count))
                        if a.count > remaining / a.element.components { continue }
                        remaining -= a.count*a.element.components
                        for f in try store.floats(i,[a.element],what:"comparison") { word(f.bitPattern) }
                        if [.ubyte,.ushort,.uint].contains(a.component) {
                            for n in try store.uints(i,[a.element],what:"comparison") { word(n) }
                        }
                    }
                    print(fields.base64EncodedString())
                    continue
                }
                let value = try GLTFImporter.encodedPayload(from:data, options:options)
                print(value.base64EncodedString())
            } catch GLTFError.notGLTF { print("!notGLTF") }
              catch let GLTFError.malformed(s) { print("!malformed " + Data(s.utf8).base64EncodedString()) }
              catch let GLTFError.limitExceeded(s) { print("!limitExceeded " + Data(s.utf8).base64EncodedString()) }
              catch let GLTFError.unsupported(s) { print("!unsupported " + Data(s.utf8).base64EncodedString()) }
              catch { fatalError(String(describing:error)) }
        }
    }
}
"""
(out/"main.swift").write_text(driver)
swift = [os.environ.get("SWIFTC","swiftc"),"-O","-j","6","-package-name","Loom","-I",out,"-module-cache-path",out/"modules"]
if args.target:
    swift.extend(["-target",args.target])
objects = []
modules = ["LoomSIMD","LoomWireBytes","LoomModelPayload"]
if sys.platform!="darwin":
    modules.insert(0,"LoomPortableSIMD")
for module in modules:
    obj = out/(module+(".obj" if os.name=="nt" else ".o"))
    subprocess.run([*swift,"-parse-as-library","-whole-module-optimization","-emit-object","-emit-module","-module-name",module,
                    "-emit-module-path",out/(module+".swiftmodule"),*sorted((src/module).glob("*.swift")),"-o",obj],check=True,cwd=out)
    objects.append(obj)
subprocess.run([*swift,*sorted((src/"LoomGLTF").glob("*.swift")),out/"main.swift",demo/"GLTFWriter3D.swift",
                src/"LoomUI/Portable/PortablePNG.swift",*objects,
                "-o",out/("swift-reference.exe" if os.name=="nt" else "swift-reference")],check=True,cwd=out)
