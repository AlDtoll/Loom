import LoomCore
import LoomGeometry

var seed: UInt64 = 413
func next(_ n: UInt64) -> Int {
    seed = seed &* 6364136223846793005 &+ 1442695040888963407
    return Int((seed >> 17) % n)
}
func part(_ span: Int) -> Double { Double(next(UInt64(2 * span + 1)) - span) / 1000 }

for round in 0..<20_000 {
    var source = VectorContent(), node = VectorNode()
    for _ in 0..<next(25) {
        let verb = VectorVerb(rawValue: UInt8(next(5)))!
        source.verbs.append(verb.rawValue)
        for _ in 0..<(verb.pointCount * 2) {
            source.points.append(round % 3 == 0 || next(2) == 0 ? Float(next(7) - 3) : Float(part(1000000)))
        }
    }
    node.verbCount = Int32(source.verbs.count)
    let t: CGAffineTransform = round % 3 == 0 ? .identity : .init(a: part(3000), b: part(1000), c: part(1000), d: part(3000), tx: part(500000), ty: part(500000))
    for moves in [false, true] {
        let r = source.pathBounds(node, at: t, moves: moves)
        print(r.isNull ? "-" : [r.origin.x, r.origin.y, r.width, r.height].map { String(Double($0).bitPattern, radix: 16) }.joined(separator: " "))
    }
}
