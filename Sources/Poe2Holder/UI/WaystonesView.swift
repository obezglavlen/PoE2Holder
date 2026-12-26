import SwiftUI
import AppKit

struct WaystonesView: View {
    @State private var pasteContent = ""
    @State private var analysis: WaystoneAnalysis?
    @State private var parsedItem: ParsedItem?
    @State private var copyConfirmation = false

    var body: some View {
        VStack(spacing: 0) {
            // Input
            VStack(spacing: 8) {
                HStack {
                    Text("Waystones")
                        .font(.headline)
                        .foregroundColor(.white)
                    Spacer()
                    Button(action: pasteFromClipboard) {
                        Label("Paste", systemImage: "doc.on.clipboard")
                            .font(.caption)
                    }
                    .buttonStyle(.bordered)
                    .tint(Theme.accent)
                }

                TextEditor(text: $pasteContent)
                    .font(.system(.caption, design: .monospaced))
                    .frame(height: 60)
                    .scrollContentBackground(.hidden)
                    .background(Theme.surface)
                    .cornerRadius(6)
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(Theme.border, lineWidth: 1))
                    .foregroundColor(Theme.textPrimary)
                    .onChange(of: pasteContent) { _, newValue in
                        parsedItem = ItemParser.parse(newValue)
                        if let item = parsedItem {
                            analysis = WaystoneAnalyzer.analyzeItem(item)
                        }
                    }
            }
            .padding(12)
            .background(Theme.surfaceHigh)

            Divider().background(Theme.border)

            // Results
            ScrollView {
                if let ws = analysis {
                    waystoneDetailView(ws)
                } else if parsedItem != nil {
                    VStack(spacing: 12) {
                        Image(systemName: "diamond")
                            .font(.largeTitle)
                            .foregroundColor(Theme.textMuted)
                        Text("Not recognized as a Waystone")
                            .foregroundColor(Theme.textSecondary)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 40)
                } else {
                    emptyStateView
                }
            }
        }
        .background(Theme.background)
        .onAppear { pasteFromClipboard() }
    }

    private func waystoneDetailView(_ ws: WaystoneAnalysis) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            // Risk & Juice header
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Risk")
                        .font(.caption)
                        .foregroundColor(Theme.textSecondary)
                    Text(ws.riskLevel.rawValue)
                        .font(.title2)
                        .fontWeight(.bold)
                        .foregroundColor(Color(hex: ws.riskLevel.color))
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(12)
                .background(Theme.surface)
                .cornerRadius(8)

                VStack(alignment: .leading, spacing: 2) {
                    Text("Juice")
                        .font(.caption)
                        .foregroundColor(Theme.textSecondary)
                    Text(ws.juiceLevel.rawValue)
                        .font(.title2)
                        .fontWeight(.bold)
                        .foregroundColor(Color(hex: ws.juiceLevel.color))
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(12)
                .background(Theme.surface)
                .cornerRadius(8)
            }

            // Tier & Level
            HStack(spacing: 12) {
                if let tier = ws.tier {
                    infoBadge("Tier", "\(tier)", Theme.accent)
                }
                if let area = ws.areaLevel {
                    infoBadge("Area Level", "\(area)", Theme.textPrimary)
                }
                if ws.corrupted {
                    infoBadge("Status", "Corrupted", Theme.corrupted)
                }
            }

            // Stats grid
            HStack(spacing: 12) {
                if let qty = ws.quantity {
                    infoBadge("Quantity", "\(qty)%", Theme.off)
                }
                if let rar = ws.rarity {
                    infoBadge("Rarity", "\(rar)%", Theme.rare)
                }
                if let pack = ws.packSize {
                    infoBadge("Pack Size", "\(pack)%", Theme.magic)
                }
                if let bonus = ws.dropChance {
                    infoBadge("Drop Chance", "\(bonus)%", Theme.accent)
                }
            }

            // Monster mods
            HStack(spacing: 12) {
                if let eff = ws.monsterEffectiveness {
                    infoBadge("Magic Mons", "\(eff)%", Theme.magic)
                }
                if let rare = ws.monsterRarity {
                    infoBadge("Rare Mons", "\(rare)%", Theme.rare)
                }
                if let rev = ws.revives {
                    infoBadge("Revives", "\(rev)", Theme.corrupted)
                }
            }

            // Warnings
            if !ws.warnings.isEmpty {
                Divider().background(Theme.border)
                Text("Warnings")
                    .font(.headline)
                    .foregroundColor(Theme.corrupted)

                ForEach(ws.warnings, id: \.self) { warning in
                    Text(warning)
                        .font(.caption)
                        .foregroundColor(Theme.textPrimary)
                        .padding(8)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Theme.surface)
                        .cornerRadius(6)
                }
            }

            // All mods flagged
            Divider().background(Theme.border)
            Text("Modifiers (\(ws.mods.count))")
                .font(.headline)
                .foregroundColor(Theme.textPrimary)

            if ws.mods.isEmpty {
                Text("No modifiers")
                    .font(.caption)
                    .foregroundColor(Theme.textMuted)
            } else {
                ForEach(Array(ws.mods), id: \.self) { flag in
                    HStack(alignment: .top, spacing: 8) {
                        Image(systemName: severityIcon(flag.severity))
                            .foregroundColor(severityColor(flag.severity))
                        VStack(alignment: .leading, spacing: 2) {
                            Text(flag.text)
                                .font(.caption)
                                .foregroundColor(flag.severity == .info ? Theme.textSecondary : Theme.textPrimary)
                            Text(flag.explanation)
                                .font(.caption2)
                                .foregroundColor(Theme.textMuted)
                        }
                    }
                    .padding(6)
                    .background(Theme.surface)
                    .cornerRadius(4)
                }
            }

            // Regex search
            if !ws.regexSearch.isEmpty {
                Divider().background(Theme.border)
                VStack(alignment: .leading, spacing: 6) {
                    Text("Stash Search Regex")
                        .font(.headline)
                        .foregroundColor(Theme.textPrimary)
                    Text(ws.regexSearch)
                        .font(.system(.caption, design: .monospaced))
                        .foregroundColor(Theme.textSecondary)
                        .padding(8)
                        .background(Theme.surface)
                        .cornerRadius(6)
                    Button(action: {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(ws.regexSearch, forType: .string)
                        copyConfirmation = true
                        DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) {
                            copyConfirmation = false
                        }
                    }) {
                        Label(copyConfirmation ? "Copied!" : "Copy Regex", systemImage: copyConfirmation ? "checkmark" : "doc.on.doc")
                            .font(.caption)
                    }
                    .buttonStyle(.bordered)
                    .tint(Theme.accent)
                }
            }
        }
        .padding(12)
    }

    private func infoBadge(_ label: String, _ value: String, _ color: Color) -> some View {
        VStack(spacing: 2) {
            Text(value)
                .font(.callout)
                .fontWeight(.bold)
                .foregroundColor(color)
            Text(label)
                .font(.caption2)
                .foregroundColor(Theme.textMuted)
        }
        .frame(minWidth: 70)
        .padding(8)
        .background(Theme.surface)
        .cornerRadius(6)
    }

    private var emptyStateView: some View {
        VStack(spacing: 16) {
            Image(systemName: "diamond")
                .font(.system(size: 40))
                .foregroundColor(Theme.textMuted)
            Text("Paste a Waystone from Path of Exile 2")
                .foregroundColor(Theme.textMuted)
                .multilineTextAlignment(.center)
            Text("Hover over a Waystone in game, press Ctrl+C, then paste here")
                .font(.caption)
                .foregroundColor(Theme.textMuted)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 60)
    }

    private func severityIcon(_ severity: WaystoneAnalysis.WaystoneModFlag.Severity) -> String {
        switch severity {
        case .lethal: "xmark.shield.fill"
        case .dangerous: "exclamationmark.shield.fill"
        case .warning: "exclamationmark.triangle.fill"
        case .info: "info.circle.fill"
        }
    }

    private func severityColor(_ severity: WaystoneAnalysis.WaystoneModFlag.Severity) -> Color {
        switch severity {
        case .lethal: .red
        case .dangerous: .orange
        case .warning: .yellow
        case .info: Theme.textMuted
        }
    }

    private func pasteFromClipboard() {
        guard let text = NSPasteboard.general.string(forType: .string) else { return }
        pasteContent = text
        parsedItem = ItemParser.parse(text)
        if let item = parsedItem {
            analysis = WaystoneAnalyzer.analyzeItem(item)
        }
    }
}
