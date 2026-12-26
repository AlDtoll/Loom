import LoomCore
import Foundation

var out = Data()
for width in 1...19 {
    for height in 1...19 {
        let pixels = (0..<(width * height * 4)).map { UInt8(truncatingIfNeeded: $0 * $0 * 31 + 250) }
        for (w, h) in [(1, 1), (width * 3, height * 3), (width + 2, height + 5), (max(1, width / 2), 2)] {
            out.append(contentsOf: LoomImageSampling.nearest(pixels: pixels, width: width, height: height, to: w, height: h)!.pixels)
        }
        for step in [LoomImageSampling.Step.enlarge(2), .halve(1), .halve(3)] {
            out.append(contentsOf: LoomImageSampling.apply(step, to: pixels, width: width, height: height)!.pixels)
        }
    }
}
for alpha in [255, 254, 200, 128, 77, 20, 3, 2, 1, 0] {
    let levels = Array(stride(from: 0, through: 40, by: alpha == 255 ? 1 : 8)) + Array(stride(from: 41, through: 255, by: alpha == 255 ? 6 : 19)) + [255]
    var pixels: [UInt8] = []
    for r in levels { for g in levels { for b in levels { pixels += [UInt8(b), UInt8(g), UInt8(r), UInt8(alpha)] } } }
    precondition(LoomLinearGray.convert(&pixels, width: levels.count, height: levels.count * levels.count, row: levels.count * 4))
    out.append(contentsOf: pixels)
}
try out.write(to: URL(fileURLWithPath: "sampling.bits"))
