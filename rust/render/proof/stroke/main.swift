import LoomCore
@testable import LoomRenderer

var seed: UInt64 = 413
func next(_ n: UInt64) -> Int {
    seed = seed &* 6364136223846793005 &+ 1442695040888963407
    return Int((seed >> 17) % n)
}

let cache = StrokeOutlines()
for round in 0..<4096 {
    var source = VectorContent(), node = VectorNode()
    for i in 0...next(8) {
        let verb = VectorVerb(rawValue: i == 0 ? 0 : UInt8(next(5)))!
        source.verbs.append(verb.rawValue)
        for _ in 0..<(verb.pointCount * 2) {
            source.points.append(round % 3 == 0 ? Float(next(5) - 2) : Float(Double(next(200001)-100000)/1000))
        }
    }
    node.verbCount = Int32(source.verbs.count)
    let trim = StrokeTrim(start: Double(next(701))/1000, end: Double(next(601)+400)/1000)
    let dash = StrokeDash([12, 8, 4], phase: round % 2 == 0 ? 0 : Double(next(401)-200)/4, scale: 1)
    var line = [String]()
    let complete = source.steps(node, stroke: trim, dash: dash, outlines: cache) { verb, points in
        line.append(String(verb.rawValue))
        for p in points {
            line.append(String(Float(p.x).bitPattern, radix: 16))
            line.append(String(Float(p.y).bitPattern, radix: 16))
        }
    }
    precondition(complete)
    print(line.joined(separator: " "))
}
