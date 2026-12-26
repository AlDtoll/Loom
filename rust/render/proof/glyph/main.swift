import CLoomHost
import Foundation
import LoomCore
@testable import LoomRenderer

let shaper = HostTextShaper()
let texts = ["", " ", "8", "Ag", "café", "ЙДÉÇ", "A\u{0}B", "a\r\nb\nc", "مرحبا 42!", "ab אב! ג", "字 形", "การทดสอบ", "😀a\u{301}", "a\tb", "אב 10 (Z)", "fiffl"]
let borrowed = loom_ink_begin()
for size in [14.0, 23.5, 34.0] {
    let face = Face(family: ".SystemUIFont", size: size, weight: 400)
    let metrics = shaper.metrics(face)
    let style = shaper.style(face)
    for text in texts {
        var values: [String] = [String(metrics.ascent.bitPattern), String(metrics.descent.bitPattern)]
        values.append("b")
        for point in HostTextShaper.breaks(in: text) { values.append(String(point)) }
        values.append("l")
        for part in shaper.readingParts(of: text) { values += [String(part.end),String(part.level),String(part.paragraph)] }
        values.append("c")
        for c in shaper.clusters(of: text, style: style) {
            values += [String(c.range.location),String(c.range.length),String(Float(c.advance).bitPattern),c.hasColor ? "1" : "0"]
        }
        for scale: Float in [1,1.5,2] {
            values.append("m")
            if let m = shaper.mask(of: text, face, italic: false, scale: scale, x: 0.25) {
                values += [String(m.x), String(m.y), String(m.width), String(m.height)]
                values.append(m.bytes.map {String($0)}.joined(separator: " "))
            }
        }
        print(values.joined(separator: " "))
    }
}
if borrowed { loom_ink_end() }
