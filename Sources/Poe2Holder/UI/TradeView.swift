import SwiftUI

struct TradeView: View {
    @Environment(AppModel.self) private var appModel
    @State private var results: [FetchedListing] = []
    @State private var isLoading = false
    @State private var errorMessage: String?

    // Filters
    @State private var selectedLeague = "Standard"
    @State private var selectedCategory: String?
    @State private var selectedRarity = "rare"
    @State private var itemName = ""
    @State private var ilvlMin = ""
    @State private var ilvlMax = ""
    @State private var qualityMin = ""
    @State private var priceMax = ""
    @State private var selectedCurrency = "chaos"

    // Equipment filters
    @State private var dpsMin = ""
    @State private var dpsMax = ""
    @State private var pdpsMin = ""
    @State private var edpsMin = ""
    @State private var armourMin = ""
    @State private var evasionMin = ""
    @State private var esMin = ""
    @State private var apsMin = ""

    // Requirements
    @State private var lvlMax = ""
    @State private var strMin = ""
    @State private var dexMin = ""
    @State private var intMin = ""

    // Misc
    @State private var isCorrupted: Bool? = nil
    @State private var showCorrupted = false
    @State private var isIdentified = true
    @State private var selectedListed: String?

    // Mods
    @State private var statFilters: [StatFilterRow] = []

    private let rarities = ["any", "normal", "magic", "rare", "unique"]
    private let listingTimes = ["Any Time", "1 hour", "3 hours", "12 hours", "1 day", "3 days", "1 week", "2 weeks", "1 month"]
    private let listingTimeKeys = [nil, "1hour", "3hours", "12hours", "1day", "3days", "1week", "2weeks", "1month"]
    private let currencies = ["chaos", "exalted", "divine", "alch", "regal", "vaal", "annul"]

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

                    filterSection("Equipment") {
                        equipmentRows
                    }

                    filterSection("Requirements") {
                        requirementsRows
                    }

                    filterSection("Mods") {
                        modsSection
                    }

                    filterSection("Trade") {
                        tradeFiltersRow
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

    private var equipmentRows: some View {
        VStack(spacing: 6) {
            filterPair("DPS", $dpsMin, $dpsMax)
            filterPair("pDPS", $pdpsMin, nil)
            filterPair("eDPS", $edpsMin, nil)
            filterPair("Armour", $armourMin, nil)
            filterPair("Evasion", $evasionMin, nil)
            filterPair("ES", $esMin, nil)
            filterPair("APS", $apsMin, nil)
        }
    }

    private func filterPair(_ label: String, _ minBinding: Binding<String>, _ maxBinding: Binding<String>?) -> some View {
        HStack(spacing: 6) {
            Text("\(label):")
                .font(.caption)
                .foregroundColor(Theme.textSecondary)
                .frame(width: 55, alignment: .leading)
            TextField("Min", text: minBinding)
                .textFieldStyle(.roundedBorder)
                .font(.caption)
                .frame(width: 60)
            if let maxBinding = maxBinding {
                Text("–")
                    .font(.caption)
                    .foregroundColor(Theme.textMuted)
                TextField("Max", text: maxBinding)
                    .textFieldStyle(.roundedBorder)
                    .font(.caption)
                    .frame(width: 60)
            }
        }
    }

    private var requirementsRows: some View {
        VStack(spacing: 6) {
            filterPair("Str", $strMin, nil)
            filterPair("Dex", $dexMin, nil)
            filterPair("Int", $intMin, nil)
            filterPair("Level", Binding(get: { "" }, set: { _ in }), $lvlMax)
        }
    }

    private var modsSection: some View {
        VStack(spacing: 6) {
            if statFilters.isEmpty {
                Text("Add mod filters to narrow results")
                    .font(.caption)
                    .foregroundColor(Theme.textMuted)
            }
            ForEach($statFilters) { $filter in
                HStack(spacing: 4) {
                    TextField("Mod", text: $filter.text)
                        .textFieldStyle(.roundedBorder)
                        .font(.caption)
                        .frame(width: 120)
                    TextField("Min", text: $filter.min)
                        .textFieldStyle(.roundedBorder)
                        .font(.caption)
                        .frame(width: 50)
                    TextField("Max", text: $filter.max)
                        .textFieldStyle(.roundedBorder)
                        .font(.caption)
                        .frame(width: 50)
                    Button(action: {
                        statFilters.removeAll { $0.id == filter.id }
                    }) {
                        Image(systemName: "xmark.circle.fill")
                            .font(.caption)
                            .foregroundColor(Theme.corrupted)
                    }
                    .buttonStyle(.plain)
                }
            }
            Button(action: {
                statFilters.append(StatFilterRow(text: "", min: "", max: ""))
            }) {
                Label("Add Mod", systemImage: "plus.circle")
                    .font(.caption)
            }
            .buttonStyle(.plain)
            .foregroundColor(Theme.accent)
        }
    }

    private var tradeFiltersRow: some View {
        VStack(spacing: 8) {
            HStack {
                Text("Price max:")
                    .font(.caption)
                    .foregroundColor(Theme.textSecondary)
                TextField("0", text: $priceMax)
                    .textFieldStyle(.roundedBorder)
                    .font(.caption)
                    .frame(width: 70)
                Picker("", selection: $selectedCurrency) {
                    ForEach(currencies, id: \.self) { c in
                        Text(c.capitalized).tag(c)
                    }
                }
                .labelsHidden()
                .frame(width: 90)
            }
            HStack {
                Text("Listed:")
                    .font(.caption)
                    .foregroundColor(Theme.textSecondary)
                Picker("", selection: $selectedListed) {
                    ForEach(0..<listingTimes.count, id: \.self) { i in
                        Text(listingTimes[i]).tag(listingTimeKeys[i])
                    }
                }
                .labelsHidden()
            }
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
        isLoading = true
        errorMessage = nil
        results = []

        // Build query (simplified for now — real trade client wired later)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
            isLoading = false
            errorMessage = "Trade search will be wired to the live API in the next phase"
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

struct StatFilterRow: Identifiable {
    var id = UUID()
    var text: String
    var min: String
    var max: String
}
