import SwiftUI

struct TradeView: View {
    @Environment(AppModel.self) private var appModel
    @Environment(\.tradeClient) private var tradeClient
    @State private var results: [FetchedListing] = []
    @State private var isLoading = false
    @State private var errorMessage: String?

    // Filters
    @State private var selectedLeague = "Standard"
    @State private var selectedRarity = "rare"
    @State private var itemName = ""
    @State private var ilvlMin = ""
    @State private var ilvlMax = ""

    private let rarities = ["any", "normal", "magic", "rare", "unique"]

    var body: some View {
        VStack(spacing: 0) {
            // Search header
            VStack(spacing: 8) {
                HStack {
                    Text("Trade Search")
                        .font(.headline)
                        .foregroundColor(.white)
                    Spacer()
                    Button(action: executeSearch) {
                        Label("Search", systemImage: "magnifyingglass")
                            .font(.caption)
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(Theme.accent)
                    .disabled(isLoading)
                }

                // League
                HStack {
                    Text("League:")
                        .font(.caption)
                        .foregroundColor(Theme.textSecondary)
                    TextField("Standard", text: $selectedLeague)
                        .textFieldStyle(.roundedBorder)
                        .frame(width: 160)
                        .font(.caption)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(12)
            .background(Theme.surfaceHigh)

            Divider().background(Theme.border)

            // Filters + Results
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    // Filters section
                    filterSection("General") {
                        itemNameFilterRow
                        categoryRarityRow
                        ilvlRow
                    }

                    // Results
                    if isLoading {
                        ProgressView()
                            .frame(maxWidth: .infinity)
                            .padding()
                    } else if let error = errorMessage {
                        Text(error)
                            .foregroundColor(Theme.corrupted)
                            .padding()
                    } else if !results.isEmpty {
                        resultsList
                    } else {
                        Text("Enter filters and press Search")
                            .foregroundColor(Theme.textMuted)
                            .frame(maxWidth: .infinity)
                            .padding()
                    }
                }
                .padding(12)
            }
        }
        .background(Theme.background)
    }

    // MARK: - Filter components

    private func filterSection(_ title: String, @ViewBuilder content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title)
                .font(.subheadline)
                .foregroundColor(Theme.accent)
            content()
        }
        .padding(10)
        .background(Theme.surface)
        .cornerRadius(8)
    }

    private var itemNameFilterRow: some View {
        HStack {
            Text("Name:")
                .font(.caption)
                .foregroundColor(Theme.textSecondary)
                .frame(width: 50, alignment: .leading)
            TextField("Item name", text: $itemName)
                .textFieldStyle(.roundedBorder)
                .font(.caption)
        }
    }

    private var categoryRarityRow: some View {
        HStack(spacing: 8) {
            Text("Rarity:")
                .font(.caption)
                .foregroundColor(Theme.textSecondary)
            Picker("", selection: $selectedRarity) {
                ForEach(rarities, id: \.self) { r in
                    Text(r.capitalized).tag(r)
                }
            }
            .labelsHidden()
            .frame(width: 100)
        }
    }

    private var ilvlRow: some View {
        HStack(spacing: 8) {
            Text("iLvl:")
                .font(.caption)
                .foregroundColor(Theme.textSecondary)
                .frame(width: 40, alignment: .leading)
            TextField("Min", text: $ilvlMin)
                .textFieldStyle(.roundedBorder)
                .font(.caption)
                .frame(width: 60)
            Text("–")
                .font(.caption)
                .foregroundColor(Theme.textMuted)
            TextField("Max", text: $ilvlMax)
                .textFieldStyle(.roundedBorder)
                .font(.caption)
                .frame(width: 60)
        }
    }

    // MARK: - Results

    private var resultsList: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Results (\(results.count))")
                .font(.headline)
                .foregroundColor(Theme.textPrimary)

            ForEach(results, id: \.id) { listing in
                resultRow(listing)
            }
        }
    }

    private func resultRow(_ listing: FetchedListing) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(listing.item.name ?? listing.item.typeLine ?? "Unknown")
                    .font(.caption)
                    .foregroundColor(intToRarityColor(listing.item.frameType ?? 0))
                    .lineLimit(1)
                Spacer()
                Text(listing.displayPrice)
                    .font(.caption)
                    .foregroundColor(Theme.accent)
            }
            if let seller = listing.listing.account?.lastCharacterName {
                Text("Seller: \(seller)")
                    .font(.caption2)
                    .foregroundColor(Theme.textMuted)
            }
            HStack(spacing: 8) {
                if let whisper = listing.listing.whisper {
                    Button("Copy Whisper") {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(whisper, forType: .string)
                    }
                    .buttonStyle(.bordered)
                    .tint(Theme.accent)
                    .controlSize(.small)
                }
            }
        }
        .padding(8)
        .background(Theme.surface)
        .cornerRadius(6)
    }

    // MARK: - Search action

    private func executeSearch() {
        guard let client = tradeClient else {
            errorMessage = "Trade client unavailable"
            return
        }
        isLoading = true
        errorMessage = nil
        results = []

        let league = selectedLeague.isEmpty ? "Standard" : selectedLeague

        var typeFilter = TradeQuery.TypeFilterValues(category: nil, rarity: nil, ilvl: nil, quality: nil)
        if selectedRarity != "any" {
            typeFilter.rarity = TradeQuery.OptionFilter(option: selectedRarity)
        }
        let ilvlRange = TradeQuery.RangeFilter(
            min: Double(ilvlMin).flatMap { $0 > 0 ? $0 : nil },
            max: Double(ilvlMax).flatMap { $0 > 0 ? $0 : nil }
        )
        if ilvlRange.min != nil || ilvlRange.max != nil {
            typeFilter.ilvl = ilvlRange
        }

        let filters = TradeQuery.TradeFilters(
            type_filters: TradeQuery.TypeFilters(filters: typeFilter)
        )
        var body = TradeQuery.QueryBody(status: TradeQuery.emptyStatus(), filters: filters)
        if !itemName.isEmpty {
            body.name = itemName
        }
        let query = TradeQuery(query: body, sort: TradeQuery.defaultSort())

        Task {
            do {
                let searchResult = try await client.search(league: league, query: query)
                guard !searchResult.result.isEmpty else {
                    await MainActor.run {
                        isLoading = false
                        errorMessage = "No results found"
                    }
                    return
                }
                let fetchIDs = Array(searchResult.result.prefix(20))
                var listings: [FetchedListing] = []
                for start in stride(from: 0, to: fetchIDs.count, by: 10) {
                    let batch = Array(fetchIDs[start..<min(start + 10, fetchIDs.count)])
                    listings.append(contentsOf: try await client.fetch(ids: batch, searchId: searchResult.id))
                }
                await MainActor.run {
                    results = listings
                    isLoading = false
                }
            } catch {
                await MainActor.run {
                    isLoading = false
                    errorMessage = error.localizedDescription
                }
            }
        }
    }

    private func intToRarityColor(_ frameType: Int) -> Color {
        switch frameType {
        case 0: Theme.normal
        case 1: Theme.magic
        case 2: Theme.rare
        case 3: Theme.unique
        case 4: Theme.gem
        case 5: Theme.currency
        default: Theme.textPrimary
        }
    }
}
