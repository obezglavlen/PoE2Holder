import SwiftUI
import AppKit

struct ItemInfoView: View {
    @Environment(AppModel.self) private var appModel

    @State private var parsedItem: ParsedItem?
    @State private var errorMessage: String?

    var body: some View {
        VStack(spacing: 0) {
            topBar
            Divider().background(Theme.border)

            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if let item = parsedItem {
                        ItemCardView(item: item)

                        if !relevantBaseStatIndices(for: item).isEmpty {
                            BaseStatsReadOnlyView(item: item)
                        }

                        if !item.typedMods.isEmpty {
                            ModsReadOnlyView(item: item)
                        }

                        detailsCard(item)
                    } else {
                        if let error = errorMessage {
                            errorBanner(error)
                        }
                        emptyStateView
                    }
                }
                .padding(14)
            }
        }
        .background(Theme.background)
        .onAppear { pasteFromClipboard(showErrors: false) }
    }

    // MARK: - Top bar

    private var topBar: some View {
        HStack {
            Text("Item Info")
                .font(.headline)
                .foregroundStyle(Theme.textPrimary)

            Spacer()

            if parsedItem != nil {
                Button(action: clearAll) {
                    Label("Clear", systemImage: "trash")
                        .font(.caption)
                }
                .buttonStyle(.plain)
                .foregroundStyle(Theme.textSecondary)
            }

            Button(action: { pasteFromClipboard() }) {
                Label("Paste", systemImage: "doc.on.clipboard")
                    .font(.caption)
            }
            .buttonStyle(.bordered)
            .tint(Theme.accent)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .background(Theme.surfaceHigh)
    }

    // MARK: - Details

    @ViewBuilder
    private func detailsCard(_ item: ParsedItem) -> some View {
        let rows = detailRows(item)
        if !rows.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Text("Details")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Theme.textPrimary)

                ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                    HStack(alignment: .top, spacing: 6) {
                        Text(row.0)
                            .font(.caption)
                            .foregroundStyle(Theme.textSecondary)
                        Spacer()
                        Text(row.1)
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(Theme.textPrimary)
                            .multilineTextAlignment(.trailing)
                    }
                }
            }
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.surface)
            .clipShape(RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(Theme.border, lineWidth: 1))
        }
    }

    private func detailRows(_ item: ParsedItem) -> [(String, String)] {
        var rows: [(String, String)] = []
        if let gemLevel = item.gemLevel {
            let value = (item.gemMaxLevel ?? 0) > 0 ? "\(gemLevel) / \(item.gemMaxLevel ?? gemLevel)" : "\(gemLevel)"
            rows.append(("Gem Level", value))
        }
        if let tier = item.waystoneTier { rows.append(("Waystone Tier", "\(tier)")) }
        if let area = item.waystoneAreaLevel { rows.append(("Area Level", "\(area)")) }
        for prop in item.properties {
            let value = prop.values.flatMap { $0 }.joined(separator: ", ")
            if !value.isEmpty { rows.append((prop.name, value)) }
        }
        for req in item.requirements {
            let value = req.values.flatMap { $0 }.joined(separator: ", ")
            if !value.isEmpty { rows.append((req.name, value)) }
        }
        return rows
    }

    // MARK: - Empty / error

    private var emptyStateView: some View {
        VStack(spacing: 14) {
            Image(systemName: "info.circle")
                .font(.system(size: 40))
                .foregroundStyle(Theme.textMuted)
            Text("Copy an item in Path of Exile 2, then press Paste")
                .foregroundStyle(Theme.textSecondary)
                .multilineTextAlignment(.center)
            Text("Or press \(appModel.hotkey.displayString) over an item in-game")
                .font(.caption)
                .foregroundStyle(Theme.textMuted)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 50)
    }

    private func errorBanner(_ error: String) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(Theme.corrupted)
            Text(error)
                .font(.caption)
                .foregroundStyle(Theme.textPrimary)
                .multilineTextAlignment(.leading)
            Spacer(minLength: 0)
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.corrupted.opacity(0.12))
        .clipShape(RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .stroke(Theme.corrupted.opacity(0.35), lineWidth: 1)
        )
    }

    // MARK: - Actions

    private func pasteFromClipboard(showErrors: Bool = true) {
        guard let text = NSPasteboard.general.string(forType: .string), !text.isEmpty else {
            Logger.log("Clipboard empty")
            if showErrors { errorMessage = "Clipboard is empty. Copy an item in-game first." }
            return
        }
        guard let item = ItemParser.parse(text) else {
            Logger.log("Item parse failed (\(text.count) chars)")
            if showErrors { errorMessage = "Clipboard does not contain a valid PoE2 item." }
            return
        }
        Logger.log("Parsed item: \(item.rarity.rawValue) \(item.name) (\(item.baseType)), mods: \(item.allMods.count)")
        parsedItem = item
        errorMessage = nil
    }

    private func clearAll() {
        parsedItem = nil
        errorMessage = nil
    }
}
