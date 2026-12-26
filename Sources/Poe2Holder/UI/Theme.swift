import SwiftUI

enum Theme {
    // Core palette — dark fantasy
    static let background = Color(hex: "0D0D0F")
    static let surface = Color(hex: "1A1A1F")
    static let surfaceHigh = Color(hex: "252530")
    static let border = Color(hex: "3A3A45")

    // Accent
    static let accent = Color(hex: "C8A96E") // gold
    static let accentDim = Color(hex: "8B7355")

    // Text
    static let textPrimary = Color(hex: "E0DCD0")
    static let textSecondary = Color(hex: "8A857C")
    static let textMuted = Color(hex: "5A554C")

    // Semantic
    static let rare = Color(hex: "D4AF37")
    static let unique = Color(hex: "AF6025")
    static let currency = Color(hex: "AA9E85")
    static let gem = Color(hex: "1BA29B")
    static let corrupted = Color(hex: "D20000")
    static let normal = Color(hex: "C8C8C8")
    static let magic = Color(hex: "8888FF")
    static let off = Color(hex: "7FFF7F")
    static let divine = Color(hex: "FFD700")
    static let chaos = Color(hex: "D4AF37")
    static let exalt = Color(hex: "FFFF77")

    // Tier colors (1 = best)
    static let tierColors: [Color] = [
        Color(hex: "FF4444"), // T0 / highest
        Color(hex: "FF4444"), // T1
        Color(hex: "FF6644"), // T2
        Color(hex: "FF8844"), // T3
        Color(hex: "FFAA44"), // T4
        Color(hex: "FFCC44"), // T5
    ]

    static let fontFamily = "Helvetica Neue"
}

extension Color {
    init(hex: String) {
        let hex = hex.trimmingCharacters(in: CharacterSet.alphanumerics.inverted)
        var int: UInt64 = 0
        Scanner(string: hex).scanHexInt64(&int)
        let r, g, b: Double
        switch hex.count {
        case 6:
            r = Double((int >> 16) & 0xFF) / 255
            g = Double((int >> 8) & 0xFF) / 255
            b = Double(int & 0xFF) / 255
            self.init(red: r, green: g, blue: b)
        default:
            self.init(white: 0.5)
        }
    }
}

extension View {
    func rowBackground() -> some View {
        self
            .listRowBackground(Theme.surface)
            .listRowSeparatorTint(Theme.border)
    }
}
