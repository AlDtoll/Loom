import Foundation
import LoomCore
@testable import LoomRenderer

GlassSetting.isSoftware = { false }
for theme in ["Day", "Night"] {
    let palette = try Palette(file: nil, name: theme)
    for mask in 0..<1024 {
        func flag(_ bit: Int) -> Bool { (mask & (1 << bit)) != 0 }
        GlassSetting.systemReducesTransparency = flag(0)
        var fields: [String: LoomCore.Value] = ["material": .string("glass"), "customTint": .bool(flag(1)), "forceBlur": .bool(flag(2)), "border": flag(3) ? .null : .bool(false), "shadow": flag(4) ? .null : .bool(false)]
        if flag(5) { fields["tint"] = .list([.double(0.75), .double(0.25), .double(0.5), .double(0.82)]) }
        if flag(6) { fields["tintAlpha"] = .double(0.5) }
        if flag(7) { fields["radius"] = .double(7) }
        if flag(8) { fields["appearance"] = .string("chrome") }
        let panel = GlassPanel(.record(LoomRecord(fields)), palette)
        let radii = panel.radii(Radii(flag(9) ? 3 : 0), in: CGSize(width: 40, height: 20))
        print(panel.fill.packed, panel.line?.packed ?? 0, panel.spec.shadow ? 1 : 0, Int(radii.tl), panel.frost.tint.packed, panel.frost.tone.packed, panel.frost.blur.bitPattern, panel.frost.saturation.bitPattern, panel.frost.brightness.bitPattern)
    }
}
