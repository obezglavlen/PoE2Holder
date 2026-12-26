import XCTest
@testable import Poe2Holder

/// The live trade API allows 5 searches per 10 seconds; pace them so the suite does not trip the 60s ban.
private actor SearchPacer {
    static let shared = SearchPacer()
    private var timestamps: [Date] = []
    private let maxSearches = 4  // 4 in 10s window (leave headroom for 5th = 429)
    private let window: TimeInterval = 10

    func waitForSlot() async {
        while true {
            prune()
            if timestamps.count < maxSearches {
                timestamps.append(Date())
                return
            }
            // Wait until the oldest slot expires
            let wait = (timestamps.first! + window).timeIntervalSinceNow + 0.1
            if wait > 0 {
                try? await Task.sleep(nanoseconds: UInt64(wait * 1_000_000_000))
            }
        }
    }

    private func prune() {
        let cutoff = Date().addingTimeInterval(-window)
        timestamps.removeAll { $0 < cutoff }
    }
}

/// Live integration tests against the real Path of Exile 2 trade API and Poe2Scout.
/// No network mocking: a red test means the live API is down or changed shape.
final class LiveTradeAPITests: XCTestCase {
    override func setUp() async throws {
        try await super.setUp()
        guard ProcessInfo.processInfo.environment["LIVE_API_TESTS"] == "1" else {
            throw XCTSkip("Set LIVE_API_TESTS=1 to run live API tests")
        }
    }

    func makeTradeClient() -> TradeClient {
        TradeClient(cache: CacheStore())
    }

    func makeScoutClient() -> Poe2ScoutClient {
        Poe2ScoutClient(cache: CacheStore())
    }

    func makeEstimator() async -> PriceEstimator {
        let cache = CacheStore()
        let trade = TradeClient(cache: cache)
        let scout = Poe2ScoutClient(cache: cache)
        let matcher = ModMatcher()
        // Preload stats so mod matching works
        if let stats = try? await trade.getStats() {
            await matcher.loadStats(stats)
        }
        return PriceEstimator(tradeClient: trade, scoutClient: scout, cache: cache, modMatcher: matcher)
    }

    // MARK: - Trade API

    func testGetLeaguesReturnsPoe2Leagues() async throws {
        let leagues = try await makeTradeClient().getLeagues()
        XCTAssertGreaterThanOrEqual(leagues.count, 1)
        for league in leagues {
            XCTAssertEqual(league.realm, "poe2")
            XCTAssertFalse(league.id.isEmpty)
        }
    }

    func testGetStatsReturnsEntries() async throws {
        let stats = try await makeTradeClient().getStats()
        XCTAssertGreaterThan(stats.count, 100)
        for entry in stats {
            XCTAssertFalse(entry.id.isEmpty)
            XCTAssertFalse(entry.text.isEmpty)
        }
        XCTAssertTrue(stats.contains { $0.type == "explicit" })
    }

    func testGetItemTypesReturnsCategories() async throws {
        let groups = try await makeTradeClient().getItemTypes()
        XCTAssertGreaterThanOrEqual(groups.count, 1)
        for group in groups {
            XCTAssertFalse(group.id.isEmpty)
            XCTAssertFalse(group.entries.isEmpty)
        }
    }

    func testSearchAndFetchRoundTrip() async throws {
        await SearchPacer.shared.waitForSlot()
        let client = makeTradeClient()
        let query = TradeQuery(
            query: TradeQuery.QueryBody(
                status: TradeQuery.StatusFilter(option: "any"),
                type: "Topaz Ring"
            ),
            sort: TradeQuery.defaultSort()
        )
        let result = try await client.search(league: "Standard", query: query)
        XCTAssertGreaterThan(result.total, 0)
        XCTAssertFalse(result.id.isEmpty)
        XCTAssertFalse(result.result.isEmpty)

        let listings = try await client.fetch(ids: Array(result.result.prefix(1)), searchId: result.id)
        XCTAssertGreaterThanOrEqual(listings.count, 1)
        let listing = try XCTUnwrap(listings.first)
        XCTAssertFalse(listing.id.isEmpty)
        XCTAssertNotNil(listing.item.name)
        XCTAssertNotNil(listing.item.typeLine)
        XCTAssertNotNil(listing.listing.price)
    }

    func testSearchWaystoneReturnsResults() async throws {
        let query = TradeQuery(
            query: TradeQuery.QueryBody(
                status: TradeQuery.StatusFilter(option: "any"),
                type: "Waystone (Tier 15)",
                filters: TradeQuery.TradeFilters(
                    map_filters: TradeQuery.MapFilters(
                        filters: TradeQuery.MapFilterValues(
                            map_tier: TradeQuery.RangeFilter(min: 14, max: 16)
                        )
                    )
                )
            ),
            sort: TradeQuery.defaultSort()
        )
        await SearchPacer.shared.waitForSlot()
        let result = try await makeTradeClient().search(league: "Standard", query: query)
        XCTAssertGreaterThan(result.total, 0)
        XCTAssertFalse(result.result.isEmpty)
    }

    func testSearchUniqueReturnsResults() async throws {
        let query = TradeQuery(
            query: TradeQuery.QueryBody(
                status: TradeQuery.StatusFilter(option: "any"),
                name: "Waistgate",
                type: "Heavy Belt",
                filters: TradeQuery.TradeFilters(
                    type_filters: TradeQuery.TypeFilters(
                        filters: TradeQuery.TypeFilterValues(
                            rarity: TradeQuery.OptionFilter(option: "unique")
                        )
                    )
                )
            ),
            sort: TradeQuery.defaultSort()
        )
        await SearchPacer.shared.waitForSlot()
        let result = try await makeTradeClient().search(league: "Standard", query: query)
        XCTAssertGreaterThan(result.total, 0)
        XCTAssertFalse(result.result.isEmpty)
    }

    // MARK: - Poe2Scout

    func testGetLeaguesReturnsNames() async {
        let names = await makeScoutClient().getLeagues()
        XCTAssertFalse(names.isEmpty)
        for name in names {
            XCTAssertFalse(name.isEmpty)
        }
    }

    func testFetchSnapshotReturnsPairs() async throws {
        let snapshot = await makeScoutClient().fetchSnapshot(league: "Standard")
        let pairs = try XCTUnwrap(snapshot)
        let divineToChaos = try XCTUnwrap(pairs["divine->chaos"], "missing divine->chaos pair in snapshot")
        XCTAssertGreaterThan(divineToChaos, 0)
    }

    func testChaosEquivalentReturnsValue() async {
        let value = await makeScoutClient().chaosEquivalent(amount: 1, currency: "divine", league: "Standard")
        XCTAssertNotNil(value)
        XCTAssertGreaterThan(value ?? 0, 0)
    }

    func testConvertChaosWithSnapshot() async throws {
        let client = makeScoutClient()
        let snapshot = await client.fetchSnapshot(league: "Standard")
        let pairs = try XCTUnwrap(snapshot)

        let chaos = client.convertChaos(amount: 10, currency: "chaos", using: pairs)
        XCTAssertEqual(chaos ?? -1, 10.0, accuracy: 0.0001)

        let divine = client.convertChaos(amount: 1, currency: "divine", using: pairs)
        XCTAssertNotNil(divine)
        XCTAssertGreaterThan(divine ?? 0, 0)
    }

    // MARK: - Price check round-trip

    func testEstimateUniqueExactMatch() async throws {
        let estimator = await makeEstimator()
        let item = ParsedItem(
            rarity: .unique,
            name: "Waistgate",
            baseType: "Heavy Belt",
            itemClass: "belts",
            itemLevel: 85,
            corrupted: false,
            identified: true
        )
        await SearchPacer.shared.waitForSlot()
        let summary = try await estimator.estimateWithMods(from: item, league: "Standard")
        XCTAssertGreaterThan(summary.totalListings, 0)
        XCTAssertNotNil(summary.medianPrice)
        XCTAssertEqual(summary.queryMode, .exact)
    }

    // Tests that trigger PriceEstimator's relaxed search must also waitForSlot() a second time.
    func testEstimateWaystone() async throws {
        let estimator = await makeEstimator()
        var item = ParsedItem(
            rarity: .waystone,
            name: "Waystone",
            baseType: "Waystone (Tier 15)",
            itemClass: "waystones",
            itemLevel: 82,
            corrupted: false,
            identified: true
        )
        item.waystoneTier = 15
        item.explicitMods = [
            ParsedItem.Mod(text: "Area has patches of Chilled Ground", tier: nil, values: [])
        ]
        await SearchPacer.shared.waitForSlot()
        let summary = try await estimator.estimateWithMods(from: item, league: "Standard")
        XCTAssertGreaterThan(summary.totalListings, 0)
        XCTAssertNotNil(summary.searchId)
    }

    func testEstimateRareRing() async throws {
        let estimator = await makeEstimator()
        var item = ParsedItem(
            rarity: .rare,
            name: "Doom Loop",
            baseType: "Topaz Ring",
            itemClass: "rings",
            itemLevel: 82,
            corrupted: false,
            identified: true
        )
        item.explicitMods = [
            ParsedItem.Mod(text: "+65 to maximum Life", tier: nil, values: [65])
        ]
        await SearchPacer.shared.waitForSlot()
        let summary = try await estimator.estimateWithMods(from: item, league: "Standard")
        XCTAssertGreaterThan(summary.totalListings, 0)
        XCTAssertGreaterThanOrEqual(summary.matchedMods, 1)
        XCTAssertNotEqual(summary.queryMode, .exact)
    }

    // MARK: - Snapshot + conversion integration

    func testSnapshotSameAcrossCalls() async throws {
        let client = makeScoutClient()
        let firstSnapshot = await client.fetchSnapshot(league: "Standard")
        let first = try XCTUnwrap(firstSnapshot)
        let secondSnapshot = await client.fetchSnapshot(league: "Standard")
        let second = try XCTUnwrap(secondSnapshot)
        XCTAssertFalse(first.isEmpty)
        XCTAssertEqual(first.count, second.count)
    }
}
