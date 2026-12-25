// Points inside the app's main window. ui win | click X Y | move X Y | out | scroll X Y DY | key CODE [cmd]
import CoreGraphics
import Foundation
let a = CommandLine.arguments
func win() -> (Int, CGRect) {
  let l = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
  for w in l where (w[kCGWindowOwnerName as String] as? String) == "track-gpui" && (w[kCGWindowLayer as String] as? Int) == 0 {
    return (w[kCGWindowNumber as String] as! Int, CGRect(dictionaryRepresentation: w[kCGWindowBounds as String] as! CFDictionary)!)
  }
  FileHandle.standardError.write("no window\n".data(using: .utf8)!); exit(1)
}
let (id, r) = win()
func pt() -> CGPoint { CGPoint(x: r.minX + Double(a[2])!, y: r.minY + Double(a[3])!) }
func mouse(_ t: CGEventType, _ p: CGPoint) { CGEvent(mouseEventSource: nil, mouseType: t, mouseCursorPosition: p, mouseButton: .left)!.post(tap: .cghidEventTap); usleep(80_000) }
switch a[1] {
case "win": print(id, r.minX, r.minY, r.width, r.height)
case "id": print(id)
case "move": mouse(.mouseMoved, pt())
case "out": mouse(.mouseMoved, CGPoint(x: r.minX - 60, y: r.midY))
case "click": mouse(.mouseMoved, pt()); mouse(.leftMouseDown, pt()); mouse(.leftMouseUp, pt())
case "scroll":
  mouse(.mouseMoved, pt())
  CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: Int32(a[4])!, wheel2: 0, wheel3: 0)!.post(tap: .cghidEventTap)
case "key":
  for down in [true, false] {
    let e = CGEvent(keyboardEventSource: nil, virtualKey: UInt16(a[2])!, keyDown: down)!
    if a.count > 3 { e.flags = .maskCommand }
    e.post(tap: .cghidEventTap); usleep(50_000)
  }
default: exit(2)
}
