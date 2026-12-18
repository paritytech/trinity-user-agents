import SwiftUI

/// Two dice, the front one square on and the back one tipped over it, drawn on a 28-point grid as in the frames.
struct RerollIcon: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        let point = { (x: CGFloat, y: CGFloat) in CGPoint(x: x, y: y) }

        path.move(to: point(20.9067, 16.3334))
        path.addLine(to: point(24.99, 12.2501))
        path.addCurve(to: point(25.6625, 10.5001), control1: point(25.4229, 11.77), control2: point(25.6625, 11.1465))
        path.addCurve(to: point(24.99, 8.75006), control1: point(25.6625, 9.85364), control2: point(25.4229, 9.23015))
        path.addLine(to: point(19.1567, 3.01006))
        path.addCurve(to: point(17.4067, 2.33761), control1: point(18.6766, 2.57719), control2: point(18.0531, 2.33761))
        path.addCurve(to: point(15.6567, 3.01006), control1: point(16.7602, 2.33761), control2: point(16.1368, 2.57719))
        path.addLine(to: point(11.6667, 7.00006))

        for pip in [point(7, 21), point(11.6667, 16.3333), point(17.5, 7), point(21, 10.5)] {
            path.move(to: pip)
            path.addLine(to: point(pip.x + 0.01167, pip.y))
        }

        path.move(to: point(4.66667, 11.6667))
        path.addLine(to: point(14, 11.6667))
        path.addCurve(to: point(16.3333, 14), control1: point(15.2887, 11.6667), control2: point(16.3333, 12.7113))
        path.addLine(to: point(16.3333, 23.3333))
        path.addCurve(to: point(14, 25.6667), control1: point(16.3333, 24.622), control2: point(15.2887, 25.6667))
        path.addLine(to: point(4.66667, 25.6667))
        path.addCurve(to: point(2.33333, 23.3333), control1: point(3.378, 25.6667), control2: point(2.33333, 24.622))
        path.addLine(to: point(2.33333, 14))
        path.addCurve(to: point(4.66667, 11.6667), control1: point(2.33333, 12.7113), control2: point(3.378, 11.6667))
        path.closeSubpath()

        let scale = min(rect.width, rect.height) / 28
        return path.applying(
            CGAffineTransform(translationX: rect.minX, y: rect.minY).scaledBy(x: scale, y: scale)
        )
    }
}
