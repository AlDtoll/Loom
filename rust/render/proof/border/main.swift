import CLoomHost
import Foundation
import LoomCore
@testable import LoomRenderer

let arguments = CommandLine.arguments
let index = Int(arguments[1])!
let captured = loom_host_capture(arguments[2], 120, 50, Float(arguments[3])!, { _, _, scale, _ in
    var canvas = Canvas()
    canvas.scale = Double(scale)
    let full = CGRect(x: 0, y: 0, width: 120, height: 50)
    canvas.fill(full, Ink(rgba: 0xffffffff))
    var radii = Radii(0)
    var bounds = full
    var edge: BoxEdge?
    var color: UInt32 = 0x00000080
    switch index {
    case 0: edge = .sides(Insets(top: 8, leading: 8, bottom: 8, trailing: 8), clipped: false)
    case 1: edge = .line(8, stroke: nil, clipped: false, dash: [], phase: 0, trim: nil)
    case 2: edge = .sides(Insets(top: 50), clipped: false)
    case 3: edge = .sides(Insets(top: 34, leading: 80, bottom: 36, trailing: 80), clipped: false)
    case 4: edge = .sides(Insets(leading: 80, trailing: 80), clipped: false)
    case 5: edge = .moving([CGRect(x: 0, y: 0, width: 120, height: 34), CGRect(x: 0, y: 14, width: 120, height: 36)], clipped: false)
    case 6...8:
        bounds = CGRect(x: 0, y: 0, width: 60, height: 18)
        edge = .sides(Insets(top: [42, 18, 9][index-6]), clipped: false)
    case 9...17:
        radii = Radii(16)
        color = 0x000000ff
        let values: [[Double]] = [[6, 0, 4, 8], [10, 8], [6, 4, 0, 4], [6, 8], [6, 0], [], [0, 4], [6, 0, 4], [6, 4, 8]]
        if let dash = LoomStrokeDash.borderIntervals(values[index-9]) {
            edge = .line(1.5, stroke: nil, clipped: false, dash: dash, phase: 0, trim: nil)
        }
    default:
        bounds = CGRect(x: 10, y: 5, width: 100, height: 40)
        color = 0xff0000ff
        if index >= 24 { radii.tl = 10; radii.br = 6 }
        let phase: Double = index == 19 ? 7 : index == 20 ? 20 : index >= 27 ? Double(index-26)*12.5 : 0
        let trim: StrokeTrim? = index == 21 ? StrokeTrim(start: 0.25, end: 0.75) : (24...26).contains(index) ? StrokeTrim(start: 0, end: Double(index-23)/4) : nil
        edge = .line(4, stroke: index == 22 || index == 23 ? 8 : nil, clipped: index == 23, dash: (24...26).contains(index) ? [] : [12,8], phase: phase, trim: trim)
    }
    edge?.paint(canvas, bounds, radii, Ink(rgba: color))
}, { _,_,_,_,_,_ in }, { _,_,_,_,_ in }, { _,_,_ in }, { _ in false })
precondition(captured)
