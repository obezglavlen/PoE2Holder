import SwiftUI
import AppKit

struct PriceCheckView: View {
    @Environment(AppModel.self) private var appModel
    @Environment(\.priceEstimator) private var priceEstimator

    @State private var parsedItem: ParsedItem?
    @State private var enabledModIndices: Set<Int> = []
    @State private var baseStatFilters: [BaseStatFilter] = BaseStatFilter.hydrated(from: nil)
    @State private var priceSummary: PriceSummary?
    @State private var isLoading = false
    @State private var errorMessage: String?

    var body: some View {
        VStack(spacing: 0) {
            topBar
            Divider().background(Theme.border)

            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if let item = parsedItem {
                        ItemCardView(item: item)

                        let baseIndices = relevantBaseStatIndices(for: item)
                        if !baseIndices.isEmpty {
                            BaseStatsEditorView(filters: baseStatFilters, indices: baseIndices) { index, min, max in
                                baseStatFilters[index].min = min
                                baseStatFilters[index].max = max
                                priceSummary = nil
                            }
                        }

                        if requiresModSelection(item), !item.allMods.isEmpty {
                            ModsListView(
                                item: item,
                                enabledIndices: enabledModIndices,
                                onToggle: toggleMod,
                                onSetAll: setAllMods
                            )
                        }

                        searchButton(item)

                        if isLoading {
                            loadingView
                        } else if let error = errorMessage {
                            errorBanner(error)
                        } else if let summary = priceSummary {
                            PriceSummaryView(summary: summary)
                        }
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
        VStack(spacing: 8) {
            HStack {
                Text("Price Check")
                    .font(.headline)
                    .foregroundStyle(Theme.textPrimary)

                Spacer()

                Button(action: { pasteFromClipboard() }) {
                    Label("Paste", systemImage: "doc.on.clipboard")
                        .font(.caption)
                }
                .buttonStyle(.bordered)
                .tint(Theme.accent)
            }

            HStack(spacing: 8) {
                Text("League")
                    .font(.caption)
                    .foregroundStyle(Theme.textSecondary)

                LeaguePicker(
                    league: appModel.currentLeague,
                    leagues: appModel.leagues,
                    onSelect: selectLeague
                )

                Spacer()

                if let item = parsedItem {
                    Text(item.rarity.rawValue)
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(rarityColor(item.rarity))
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(rarityColor(item.rarity).opacity(0.15))
                        .clipShape(Capsule())
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .background(Theme.surfaceHigh)
    }

    // MARK: - Search

    private func searchButton(_ item: ParsedItem) -> some View {
        Button(action: checkPrice) {
            HStack(spacing: 6) {
                if isLoading {
                    ProgressView()
                        .controlSize(.small)
                } else {
                    Image(systemName: "magnifyingglass")
                }
                Text(isLoading ? "Searching..." : "Search Trade")
            }
            .font(.callout.weight(.semibold))
            .frame(maxWidth: .infinity)
            .padding(.vertical, 6)
        }
        .buttonStyle(.borderedProminent)
        .tint(Theme.accent)
        .disabled(isLoading || !canSearch(item))
    }

    private func canSearch(_ item: ParsedItem) -> Bool {
        if requiresModSelection(item) {
            return !enabledModIndices.isEmpty
        }
        return true
    }

    // MARK: - Loading / error / empty

    private var loadingView: some View {
        VStack(spacing: 12) {
            ProgressView()
                .scaleEffect(1.3)
                .tint(Theme.accent)
            Text("Searching Path of Exile 2 trade...")
                .font(.caption)
                .foregroundStyle(Theme.textSecondary)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 30)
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

    private var emptyStateView: some View {
        VStack(spacing: 14) {
            Image(systemName: "tag")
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

    // MARK: - Actions

    private func selectLeague(_ league: String) {
        appModel.currentLeague = league
        DataStore.shared.league = league
        Logger.log("League selected: \(league)")
    }

    private func toggleMod(_ index: Int) {
        if enabledModIndices.contains(index) {
            enabledModIndices.remove(index)
        } else {
            enabledModIndices.insert(index)
        }
        priceSummary = nil
    }

    private func setAllMods(_ enabled: Bool) {
        guard let item = parsedItem else { return }
        enabledModIndices = enabled ? Set(item.allMods.indices) : []
        priceSummary = nil
    }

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
        enabledModIndices = Set(item.allMods.indices)
        baseStatFilters = BaseStatFilter.hydrated(from: item)
        priceSummary = nil
        errorMessage = nil
    }

    private func checkPrice() {
        guard let item = parsedItem else { return }
        guard let estimator = priceEstimator else {
            errorMessage = "Price service is not available."
            return
        }

        isLoading = true
        errorMessage = nil
        priceSummary = nil

        let indices = enabledModIndices
        let baseStats = BaseStatFilters(filters: baseStatFilters)
        let league = appModel.currentLeague
        Logger.log("Search query: \(item.name) league=\(league) mods=\(indices.sorted().description) baseStats=\(baseStats.cacheDescriptor)")

        Task {
            do {
                let summary = try await estimator.estimateWithMods(
                    from: item,
                    league: league,
                    selectedModIndices: indices,
                    baseStats: baseStats
                )
                let median = summary.medianPrice.map { String(format: "%.1f", $0) } ?? "n/a"
                Logger.log("Search results: \(summary.totalListings) listings, median=\(median)")
                priceSummary = summary
                isLoading = false
            } catch {
                Logger.log("Search failed: \(error.localizedDescription)")
                errorMessage = error.localizedDescription
                isLoading = false
            }
        }
    }
}
