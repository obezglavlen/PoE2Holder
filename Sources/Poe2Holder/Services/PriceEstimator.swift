import Foundation
import SwiftUI

// MARK: - Price Summary

struct PriceSummary: Identifiable {
    let id = UUID()
    let queryMode: QueryMode
    let results: [PricedResult]
    let minPrice: Double?
    let maxPrice: Double?
    let medianPrice: Double?
    let meanPrice: Double?
    let totalListings: Int
    let matchedMods: Int
    let unmatchedMods: Int
    let searchId: String?
    let currency: String
    let league: String
    let sourceItem: ParsedItem?
    let matched: [ModMatch]
    let unmatched: [ParsedItem.Mod]
    let listings: [FetchedListing]
    let isCached: Bool

    /// Human-readable label for the dominant listing currency id.
    var currencyLabel: String {
        switch currency.lowercased() {
        case "divine": return "Divine"
        case "chaos": return "Chaos"
        case "exalted": return "Exalted"
        case "alch": return "Alchemy"
        case "regal": return "Regal"
        case "vaal": return "Vaal"
        case "annul": return "Annulment"
        case "mirror": return "Mirror"
        case "aug": return "Augmentation"
        case "transmute": return "Transmutation"
        default: return currency
        }
    }

    enum QueryMode: String {
        case exact // unique/currency: exact name match
        case similar // rare/waystone: all matched mods ANDed
        case relaxed // fallback: count of matched mods
    }
}

struct PricedResult: Identifiable {
    let id = UUID()
    let listing: FetchedListing
    let chaosValue: Double?
    let divineValue: Double?
    let whisper: String?
}

enum PriceError: Error, LocalizedError {
    case noClipboardText
    case parseFailed
    case notEnoughMods
    case searchFailed(TradeError)
    case noResults
    case tooFewResults(Int)
    case networkUnavailable

    var errorDescription: String? {
        switch self {
        case .noClipboardText: "Clipboard empty"
        case .parseFailed: "Not a valid PoE2 item"
        case .notEnoughMods: "No mods to search"
        case .searchFailed(let e): e.localizedDescription
        case .noResults: "No matching listings"
        case .tooFewResults(let n): "Only \(n) results found"
        case .networkUnavailable: "No network connection"
        }
    }
}

// MARK: - Base stat filters

/// User-supplied equipment stat ranges for mod-based searches, keyed like the trade API.
struct BaseStatFilters: Equatable {
    var dps: TradeQuery.RangeFilter?
    var pdps: TradeQuery.RangeFilter?
    var edps: TradeQuery.RangeFilter?
    var ar: TradeQuery.RangeFilter?
    var ev: TradeQuery.RangeFilter?
    var es: TradeQuery.RangeFilter?

    var isEmpty: Bool { dps == nil && pdps == nil && edps == nil && ar == nil && ev == nil && es == nil }

    /// Stable string for the summary cache key.
    var cacheDescriptor: String {
        func f(_ r: TradeQuery.RangeFilter?) -> String {
            guard let r else { return "-" }
            return "\(r.min.map { String($0) } ?? "")-\(r.max.map { String($0) } ?? "")"
        }
        return [f(dps), f(pdps), f(edps), f(ar), f(ev), f(es)].joined(separator: ",")
    }
}

extension BaseStatFilters {
    /// Maps the 6 editable rows (DPS, pDPS, eDPS, Armour, Evasion, Energy Shield) to API filters.
    init(filters: [BaseStatFilter]) {
        self.init()
        func range(_ index: Int) -> TradeQuery.RangeFilter? {
            guard filters.indices.contains(index) else { return nil }
            return filters[index].range()
        }
        dps = range(0)
        pdps = range(1)
        edps = range(2)
        ar = range(3)
        ev = range(4)
        es = range(5)
    }
}

// MARK: - Price math

/// Pure price aggregation, kept outside the actor so it can be unit tested directly.
enum PriceMath {
    struct Aggregate: Equatable {
        let min: Double?
        let max: Double?
        let median: Double?
        let mean: Double?
        /// The currency label for the dominant currency, or nil if no priced entries.
        let currency: String?
    }

    /// Given (amount, currency) pairs, aggregate by dominant currency.
    static func aggregate(_ entries: [(amount: Double, currency: String)]) -> Aggregate {
        guard !entries.isEmpty else { return Aggregate(min: nil, max: nil, median: nil, mean: nil, currency: nil) }
        var byCurrency: [String: [Double]] = [:]
        var order: [String] = []
        for e in entries {
            if byCurrency[e.currency] == nil { order.append(e.currency) }
            byCurrency[e.currency, default: []].append(e.amount)
        }
        var dominant = order.first!
        var best = -1
        for c in order {
            let n = byCurrency[c]!.count
            if n > best {
                best = n
                dominant = c
            }
        }
        let sorted = byCurrency[dominant]!.sorted()
        let mean = sorted.reduce(0, +) / Double(sorted.count)
        let median: Double = {
            let m = sorted.count / 2
            if sorted.count % 2 == 0 { return (sorted[m - 1] + sorted[m]) / 2.0 }
            return sorted[m]
        }()
        return Aggregate(min: sorted.first, max: sorted.last, median: median, mean: mean, currency: dominant)
    }
}

// MARK: - Service

/// Orchestrates price checking: parse → match → search → fetch → price.
/// Shared app-wide; clients and the mod matcher are injected so stats are fetched once.
actor PriceEstimator {
    private let tradeClient: TradeClient
    private let scoutClient: Poe2ScoutClient
    private let cache: CacheStore
    private let modMatcher: ModMatcher

    // PriceSummary holds non-Codable API models, so summaries live in memory with the same TTLs.
    private var summaryCache: [String: (summary: PriceSummary, expiresAt: Date)] = [:]

    private let maxSearchResults = 20
    private let minResultsForSummary = 3
    private let maxFetchBatchSize = 10

    init(tradeClient: TradeClient, scoutClient: Poe2ScoutClient, cache: CacheStore, modMatcher: ModMatcher) {
        self.tradeClient = tradeClient
        self.scoutClient = scoutClient
        self.cache = cache
        self.modMatcher = modMatcher
    }

    /// Price check a parsed item against the given league using every mod.
    func estimate(from item: ParsedItem, league: String) async throws -> PriceSummary {
        try await estimateWithMods(from: item, league: league, selectedModIndices: nil)
    }

    /// Price check using only the mods at `selectedModIndices` (indices into `item.allMods`).
    /// Pass nil to use every mod. Exact-match items (uniques, currency, gems) ignore the selection.
    /// `baseStats` adds user-supplied DPS/armour/evasion/ES ranges for mod-based searches.
    func estimateWithMods(
        from item: ParsedItem,
        league: String,
        selectedModIndices: Set<Int>? = nil,
        baseStats: BaseStatFilters = BaseStatFilters()
    ) async throws -> PriceSummary {
        switch item.rarity {
        case .currency, .gem, .unique:
            return try await estimateExact(item: item, league: league)
        case .rare, .waystone, .magic:
            return try await estimateModSearch(
                item: item,
                league: league,
                selectedModIndices: selectedModIndices,
                baseStats: baseStats
            )
        default:
            throw PriceError.notEnoughMods
        }
    }

    // MARK: - Exact match (uniques, currency, gems)

    private func estimateExact(item: ParsedItem, league: String) async throws -> PriceSummary {
        let cacheKey = cacheKeyFor(item: item, league: league, mode: "exact")
        if let cached = cachedSummary(for: cacheKey) { return cached }

        Logger.log("Exact search: \(item.name) (\(item.rarity.rawValue)) league=\(league)")

        var name: String?
        var filters: TradeQuery.TradeFilters?

        if item.rarity == .unique {
            name = item.name
            filters = TradeQuery.TradeFilters(
                type_filters: TradeQuery.TypeFilters(
                    filters: TradeQuery.TypeFilterValues(
                        category: nil,
                        rarity: TradeQuery.OptionFilter(option: "unique"),
                        ilvl: nil,
                        quality: nil
                    )
                )
            )
        } else if item.rarity == .gem {
            name = item.name
            var miscValues = TradeQuery.MiscFilterValues()
            if let gemLevel = item.gemLevel {
                miscValues.gem_level = TradeQuery.RangeFilter(min: Double(gemLevel), max: Double(gemLevel))
            }
            if item.corrupted {
                miscValues.corrupted = TradeQuery.OptionFilter(option: "true")
            }
            filters = TradeQuery.TradeFilters(
                misc_filters: TradeQuery.MiscFilters(filters: miscValues)
            )
        }

        let query = TradeQuery(
            query: TradeQuery.QueryBody(
                status: TradeQuery.StatusFilter(option: "any"),
                name: name,
                type: item.baseType,
                filters: filters
            ),
            sort: TradeQuery.defaultSort()
        )

        let results = try await searchAndFetch(query: query, league: league)
        let summary = try await buildSummary(
            results: results,
            queryMode: .exact,
            league: league,
            item: item,
            matched: [],
            unmatched: [],
            searchId: results.searchId
        )

        storeSummary(summary, for: cacheKey, ttl: CacheStore.TTL.priceCheck)
        return summary
    }

    // MARK: - Mod-based search (rares, waystones, magic)

    private func estimateModSearch(
        item: ParsedItem,
        league: String,
        selectedModIndices: Set<Int>?,
        baseStats: BaseStatFilters
    ) async throws -> PriceSummary {
        // The startup preload may still be running or may have failed; load stats on demand.
        let statsLoaded = await modMatcher.isLoaded
        if !statsLoaded {
            Logger.log("Trade stats not loaded yet; fetching before matching")
            do {
                let stats = try await tradeClient.getStats()
                await modMatcher.loadStats(stats)
                Logger.log("Trade stats loaded: \(stats.count) entries")
            } catch {
                Logger.log("Trade stats load failed: \(error.localizedDescription)")
                throw PriceError.searchFailed(.networkError("Could not load trade stats: \(error.localizedDescription)"))
            }
        }

        let (matched, unmatched) = await modMatcher.matchAll(from: item, selectedIndices: selectedModIndices)
        let selectionLabel = selectedModIndices.map { $0.sorted().description } ?? "all"
        Logger.log("Mod match for \(item.name): \(matched.count) matched, \(unmatched.count) unmatched (selected: \(selectionLabel))")

        guard !matched.isEmpty else {
            throw PriceError.notEnoughMods
        }

        let available = await modMatcher.statIDs()
        let conversion = PseudoConverter.convert(matched: matched, availableStatIDs: available)

        let selectionKey = selectedModIndices.map { $0.sorted().map(String.init).joined(separator: ",") } ?? "all"
        let cacheKey = cacheKeyFor(
            item: item,
            league: league,
            mode: "similar:\(selectionKey):base:\(baseStats.cacheDescriptor):pseudo:\(conversion.pseudoIDs.joined(separator: ","))"
        )
        if let cached = cachedSummary(for: cacheKey) { return cached }

        // Build explicit AND filters for matched mods not folded into pseudo totals
        let explicitStatFilters = matched.enumerated().compactMap { index, modMatch -> TradeQuery.StatCondition? in
            guard !conversion.consumedIndices.contains(index) else { return nil }
            return TradeQuery.StatCondition(
                id: modMatch.result.statID,
                value: modMatch.mod.values.isEmpty ? nil : TradeQuery.ValueRange(
                    min: modMatch.mod.values.min().map { max(0, $0 * 0.8) },
                    max: modMatch.mod.values.max().map { $0 * 1.2 }
                ),
                disabled: modMatch.result.confidence < 0.5
            )
        }
        let allStatFilters = conversion.pseudoFilters + explicitStatFilters
        let activeCount = allStatFilters.filter { !$0.disabled }.count
        let enabledFilters = allStatFilters.filter { !$0.disabled }
        guard !enabledFilters.isEmpty else {
            throw PriceError.notEnoughMods
        }

        let statGroup = TradeQuery.StatFilterGroup(
            type: "and",
            filters: enabledFilters,
            value: nil
        )

        let category = categoryForItemClass(item.itemClass)
        let equipmentFilters = equipmentFilters(for: baseStats)
        // Waystones rely on the map.waystone category plus map_tier; the API rejects item type strings.
        // Magic names don't match the type line, so rely on category + rarity (base type when the class has no category).
        let searchType: String?
        let searchRarity: TradeQuery.OptionFilter?
        let mapFilters: TradeQuery.MapFilters?
        switch item.rarity {
        case .waystone:
            searchType = nil  // category "map.waystone" is already set, type isn't needed
            searchRarity = nil
            mapFilters = item.waystoneTier.map { tier in
                TradeQuery.MapFilters(filters: TradeQuery.MapFilterValues(
                    map_tier: TradeQuery.RangeFilter(min: Double(tier), max: Double(tier)),
                    map_packsize: nil,
                    map_iir: nil,
                    map_bonus: nil,
                    map_magic_monsters: nil,
                    map_rare_monsters: nil,
                    map_revives: nil
                ))
            }
        case .magic:
            searchType = category == nil ? item.baseType : nil
            searchRarity = TradeQuery.OptionFilter(option: "magic")
            mapFilters = nil
        default:
            searchType = item.baseType
            searchRarity = TradeQuery.OptionFilter(option: "rare")
            mapFilters = nil
        }
        let typeFilters = TradeQuery.TradeFilters(
            type_filters: TradeQuery.TypeFilters(
                filters: TradeQuery.TypeFilterValues(
                    category: category.map { TradeQuery.OptionFilter(option: $0) },
                    rarity: searchRarity,
                    ilvl: item.itemLevel.map { ilvl in
                        TradeQuery.RangeFilter(min: Double(max(0, ilvl - 5)), max: Double(ilvl + 5))
                    },
                    quality: nil
                )
            ),
            equipment_filters: equipmentFilters,
            map_filters: mapFilters
        )

        var query = TradeQuery(
            query: TradeQuery.QueryBody(
                status: TradeQuery.StatusFilter(option: "any"),
                type: searchType,
                stats: [statGroup],
                filters: typeFilters
            ),
            sort: TradeQuery.defaultSort()
        )

        Logger.log("Mod search: \(item.name) league=\(league) type=\(searchType ?? "nil") rarity=\(item.rarity.rawValue) category=\(category ?? "nil") filters=\(statGroup.filters.map(\.id)) pseudo=\(conversion.pseudoIDs)")

        // First attempt: AND all mods
        var results = try await searchAndFetch(query: query, league: league)
        var mode: PriceSummary.QueryMode = .similar

        if results.total < minResultsForSummary && activeCount > 3 {
            // Relaxed: use "count" mode — at least N-2 mods
            let relaxedGroup = TradeQuery.StatFilterGroup(
                type: "count",
                filters: allStatFilters,
                value: TradeQuery.StatCountValue(min: max(1, activeCount - 2))
            )
            query = TradeQuery(
                query: TradeQuery.QueryBody(
                    status: TradeQuery.StatusFilter(option: "any"),
                    type: searchType,
                    stats: [relaxedGroup],
                    filters: typeFilters
                ),
                sort: TradeQuery.defaultSort()
            )
            Logger.log("Relaxed search: \(item.name) min=\(max(1, activeCount - 2)) mods")
            results = try await searchAndFetch(query: query, league: league)
            mode = .relaxed
        }

        let summary = try await buildSummary(
            results: results,
            queryMode: mode,
            league: league,
            item: item,
            matched: matched,
            unmatched: unmatched,
            searchId: results.searchId
        )

        storeSummary(summary, for: cacheKey, ttl: CacheStore.TTL.priceCheck)
        return summary
    }

    // MARK: - Private Helpers

    /// Build equipment stat ranges from the user-edited base stat filters.
    private func equipmentFilters(for baseStats: BaseStatFilters) -> TradeQuery.EquipmentFilters? {
        guard !baseStats.isEmpty else { return nil }
        let values = TradeQuery.EquipmentFilterValues(
            damage: nil,
            aps: nil,
            crit: nil,
            dps: baseStats.dps,
            pdps: baseStats.pdps,
            edps: baseStats.edps,
            ar: baseStats.ar,
            ev: baseStats.ev,
            es: baseStats.es,
            ward: nil,
            block: nil,
            spirit: nil,
            rune_sockets: nil
        )
        return TradeQuery.EquipmentFilters(filters: values)
    }

    private func categoryForItemClass(_ itemClass: String?) -> String? {
        guard let c = itemClass?.lowercased() else { return nil }
        let map: [String: String] = [
            "body armours": "armour.chest",
            "helmets": "armour.helmet",
            "gloves": "armour.gloves",
            "boots": "armour.boots",
            "shields": "armour.shield",
            "foci": "armour.focus",
            "quivers": "armour.quiver",
            "amulets": "accessory.amulet",
            "rings": "accessory.ring",
            "belts": "accessory.belt",
            "one hand swords": "weapon.onesword",
            "two hand swords": "weapon.twosword",
            "one hand axes": "weapon.oneaxe",
            "two hand axes": "weapon.twoaxe",
            "one hand maces": "weapon.onemace",
            "two hand maces": "weapon.twomace",
            "staves": "weapon.staff",
            "quarterstaves": "weapon.warstaff",
            "bows": "weapon.bow",
            "crossbows": "weapon.crossbow",
            "wands": "weapon.wand",
            "sceptres": "weapon.sceptre",
            "spears": "weapon.spear",
            "flails": "weapon.flail",
            "claws": "weapon.claw",
            "daggers": "weapon.dagger",
            "maps": "map.waystone",
            "waystones": "map.waystone",
            "tablets": "map.tablet",
        ]
        return map[c]
    }

    private struct SearchAndFetchResult {
        let results: [PricedResult]
        let total: Int
        let searchId: String?
    }

    private func searchAndFetch(query: TradeQuery, league: String) async throws -> SearchAndFetchResult {
        let searchResult: TradeSearchResult
        do {
            searchResult = try await tradeClient.search(league: league, query: query)
        } catch let error as TradeError {
            Logger.log("Trade search error: \(error.localizedDescription)")
            throw PriceError.searchFailed(error)
        } catch {
            Logger.log("Trade search error: \(error.localizedDescription)")
            throw PriceError.searchFailed(.networkError(error.localizedDescription))
        }

        Logger.log("Trade search returned \(searchResult.total) total, id=\(searchResult.id)")

        guard !searchResult.result.isEmpty else {
            // Keep the search id so the UI can still open this exact search on the trade site.
            return SearchAndFetchResult(results: [], total: 0, searchId: searchResult.id)
        }

        // Fetch first N results in API-sized batches (max 10 ids per fetch)
        let fetchIDs = Array(searchResult.result.prefix(maxSearchResults))
        var listings: [FetchedListing] = []
        for start in stride(from: 0, to: fetchIDs.count, by: maxFetchBatchSize) {
            let batch = Array(fetchIDs[start..<min(start + maxFetchBatchSize, fetchIDs.count)])
            do {
                let fetched = try await tradeClient.fetch(ids: batch, searchId: searchResult.id)
                listings.append(contentsOf: fetched)
            } catch {
                Logger.log("Trade fetch error: \(error.localizedDescription)")
            }
        }

        // Fetch the exchange snapshot once for the whole batch; on failure skip conversions instead of retrying per listing.
        let rates: [String: Double]?
        if listings.isEmpty {
            rates = nil
        } else {
            rates = await scoutClient.fetchSnapshot(league: league)
            if rates == nil {
                Logger.log("Poe2Scout snapshot unavailable for \(league); skipping currency conversions")
            }
        }

        // Price each listing
        var priced: [PricedResult] = []
        for listing in listings {
            let price = listing.listing.price
            let chaosVal: Double?
            if let rates, let amount = price?.amount, let currency = price?.currency {
                chaosVal = scoutClient.convertChaos(amount: amount, currency: currency, using: rates)
            } else {
                chaosVal = nil
            }

            priced.append(PricedResult(
                listing: listing,
                chaosValue: chaosVal,
                divineValue: nil,
                whisper: listing.listing.whisper
            ))
        }

        return SearchAndFetchResult(
            results: priced.sorted { ($0.chaosValue ?? .infinity) < ($1.chaosValue ?? .infinity) },
            total: searchResult.total,
            searchId: searchResult.id
        )
    }

    private func buildSummary(
        results: SearchAndFetchResult,
        queryMode: PriceSummary.QueryMode,
        league: String,
        item: ParsedItem,
        matched: [ModMatch],
        unmatched: [ParsedItem.Mod],
        searchId: String?
    ) async throws -> PriceSummary {
        // Always return a summary, even for 1–2 listings or zero results, so the UI can show
        // whatever was found and still offer "Open in Trade" for the search.
        // Compute the summary from raw listing prices so it never depends on currency conversion.
        let pricedEntries: [(amount: Double, currency: String)] = results.results.compactMap { result in
            guard let price = result.listing.listing.price,
                  let amount = price.amount,
                  let currency = price.currency else { return nil }
            return (amount, currency)
        }
        let aggregate = PriceMath.aggregate(pricedEntries)

        return PriceSummary(
            queryMode: queryMode,
            results: results.results,
            minPrice: aggregate.min,
            maxPrice: aggregate.max,
            medianPrice: aggregate.median,
            meanPrice: aggregate.mean,
            totalListings: results.total,
            matchedMods: matched.count,
            unmatchedMods: unmatched.count,
            searchId: searchId,
            currency: aggregate.currency ?? "chaos",
            league: league,
            sourceItem: item,
            matched: matched,
            unmatched: unmatched,
            listings: results.results.map { $0.listing },
            isCached: false
        )
    }

    private func cachedSummary(for key: String) -> PriceSummary? {
        guard let entry = summaryCache[key] else { return nil }
        guard entry.expiresAt > Date() else {
            summaryCache[key] = nil
            return nil
        }
        let s = entry.summary
        return PriceSummary(
            queryMode: s.queryMode,
            results: s.results,
            minPrice: s.minPrice,
            maxPrice: s.maxPrice,
            medianPrice: s.medianPrice,
            meanPrice: s.meanPrice,
            totalListings: s.totalListings,
            matchedMods: s.matchedMods,
            unmatchedMods: s.unmatchedMods,
            searchId: s.searchId,
            currency: s.currency,
            league: s.league,
            sourceItem: s.sourceItem,
            matched: s.matched,
            unmatched: s.unmatched,
            listings: s.listings,
            isCached: true
        )
    }

    private func storeSummary(_ summary: PriceSummary, for key: String, ttl: TimeInterval) {
        summaryCache[key] = (summary, Date().addingTimeInterval(ttl))
    }

    private func cacheKeyFor(item: ParsedItem, league: String, mode: String) -> String {
        let modKey = item.allMods.map { $0.text }.sorted().joined(separator: "|")
        return "price:\(league):\(mode):\(item.rarity.rawValue):\(item.name.hashValue):\(modKey.hashValue)"
    }
}

// MARK: - Environment

private struct PriceEstimatorKey: EnvironmentKey {
    static let defaultValue: PriceEstimator? = nil
}

extension EnvironmentValues {
    var priceEstimator: PriceEstimator? {
        get { self[PriceEstimatorKey.self] }
        set { self[PriceEstimatorKey.self] = newValue }
    }
}
