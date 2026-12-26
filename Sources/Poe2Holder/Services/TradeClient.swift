import Foundation
import SwiftUI

// MARK: - Trade API Models

struct TradeSearchResult: Decodable {
    let id: String
    let total: Int
    let result: [String]
}

struct TradeFetchResult: Decodable {
    let result: [FetchedListing]

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        // Sold/unavailable listings come back as `null`; drop them instead of failing the whole batch.
        result = try container.decodeIfPresent([FetchedListing?].self, forKey: .result)?.compactMap { $0 } ?? []
    }

    enum CodingKeys: String, CodingKey {
        case result
    }
}

struct FetchedListing: Decodable {
    let id: String
    let item: FetchedItem
    let listing: ListingInfo

    enum CodingKeys: String, CodingKey { case id, item, listing }
}

extension FetchedListing {
    /// Tolerant decode: missing fields fall back to empty values instead of failing the whole batch.
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = (try? c.decodeIfPresent(String.self, forKey: .id)) ?? nil ?? ""
        item = (try? c.decodeIfPresent(FetchedItem.self, forKey: .item)) ?? nil ?? FetchedItem()
        listing = (try? c.decodeIfPresent(ListingInfo.self, forKey: .listing)) ?? nil ?? ListingInfo()
    }
}

struct FetchedItem: Decodable {
    var name: String? = nil
    var typeLine: String? = nil
    var baseType: String? = nil
    var itemLevel: Int? = nil
    var icon: String? = nil
    var identified: Bool? = nil
    var corrupted: Bool? = nil
    var frameType: Int? = nil
    var properties: [ItemProperty]? = nil
    var requirements: [ItemProperty]? = nil
    var explicitMods: [String]? = nil
    var implicitMods: [String]? = nil
    var enchantMods: [String]? = nil
    var craftedMods: [String]? = nil
    var fracturedMods: [String]? = nil
    var runeMods: [String]? = nil
    var sockets: [ItemSocket]? = nil
    var stackSize: Int? = nil
    var maxStackSize: Int? = nil

    enum CodingKeys: String, CodingKey {
        case name, typeLine, baseType, itemLevel, ilvl, icon, identified, corrupted,
             frameType, properties, requirements, explicitMods, implicitMods,
             enchantMods, craftedMods, fracturedMods, runeMods, sockets,
             stackSize, maxStackSize
    }
}

extension FetchedItem {
    /// Tolerant decode: the API sends `ilvl`, and any unexpected field shape is dropped instead of throwing.
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        func decode<T: Decodable>(_ key: CodingKeys) -> T? {
            (try? c.decodeIfPresent(T.self, forKey: key)) ?? nil
        }
        name = decode(.name)
        typeLine = decode(.typeLine)
        baseType = decode(.baseType)
        itemLevel = decode(.ilvl) ?? decode(.itemLevel)
        icon = decode(.icon)
        identified = decode(.identified)
        corrupted = decode(.corrupted)
        frameType = decode(.frameType)
        properties = decode(.properties)
        requirements = decode(.requirements)
        explicitMods = decode(.explicitMods)
        implicitMods = decode(.implicitMods)
        enchantMods = decode(.enchantMods)
        craftedMods = decode(.craftedMods)
        fracturedMods = decode(.fracturedMods)
        runeMods = decode(.runeMods)
        sockets = decode(.sockets)
        stackSize = decode(.stackSize)
        maxStackSize = decode(.maxStackSize)
    }
}

struct ItemProperty: Decodable {
    let name: String
    let values: [[String]]
    let displayMode: Int?
    let type: Int?

    enum CodingKeys: String, CodingKey { case name, values, displayMode, type }
}

extension ItemProperty {
    /// Property values mix strings and numbers (e.g. `[["40%", 1]]`); coerce every element to String.
    private struct AnyString: Decodable {
        let value: String
        init(from decoder: Decoder) throws {
            let c = try decoder.singleValueContainer()
            if let s = try? c.decode(String.self) {
                value = s
            } else if let i = try? c.decode(Int.self) {
                value = String(i)
            } else if let d = try? c.decode(Double.self) {
                value = String(d)
            } else {
                value = ""
            }
        }
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = (try? c.decodeIfPresent(String.self, forKey: .name)) ?? nil ?? ""
        let rawValues: [[AnyString]]? = (try? c.decodeIfPresent([[AnyString]].self, forKey: .values)) ?? nil
        values = (rawValues ?? []).map { $0.map(\.value) }
        displayMode = (try? c.decodeIfPresent(Int.self, forKey: .displayMode)) ?? nil
        type = (try? c.decodeIfPresent(Int.self, forKey: .type)) ?? nil
    }
}

struct ItemSocket: Decodable {
    var group: Int? = nil
    var sColour: String? = nil
}

struct ListingInfo: Decodable {
    var indexed: String? = nil
    var price: ListingPrice? = nil
    var whisper: String? = nil
    var account: ListingAccount? = nil

    enum CodingKeys: String, CodingKey { case indexed, price, whisper, account }
}

extension ListingInfo {
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        indexed = (try? c.decodeIfPresent(String.self, forKey: .indexed)) ?? nil
        price = (try? c.decodeIfPresent(ListingPrice.self, forKey: .price)) ?? nil
        whisper = (try? c.decodeIfPresent(String.self, forKey: .whisper)) ?? nil
        account = (try? c.decodeIfPresent(ListingAccount.self, forKey: .account)) ?? nil
    }
}

struct ListingPrice: Decodable {
    let type: String?
    let amount: Double?
    let currency: String?

    enum CodingKeys: String, CodingKey { case type, amount, currency }
}

extension ListingPrice {
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        type = (try? c.decodeIfPresent(String.self, forKey: .type)) ?? nil
        currency = (try? c.decodeIfPresent(String.self, forKey: .currency)) ?? nil
        // Amount can arrive as Int, Double or numeric string depending on the listing.
        if let d = (try? c.decodeIfPresent(Double.self, forKey: .amount)) ?? nil {
            amount = d
        } else if let s = (try? c.decodeIfPresent(String.self, forKey: .amount)) ?? nil, let d = Double(s) {
            amount = d
        } else {
            amount = nil
        }
    }
}

struct ListingAccount: Decodable {
    let name: String?
    let lastCharacterName: String?

    enum CodingKeys: String, CodingKey { case name, lastCharacterName }
}

extension ListingAccount {
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = (try? c.decodeIfPresent(String.self, forKey: .name)) ?? nil
        lastCharacterName = (try? c.decodeIfPresent(String.self, forKey: .lastCharacterName)) ?? nil
    }
}

struct LeagueData: Decodable {
    let result: [LeagueInfo]
}

struct LeagueInfo: Codable {
    let id: String
    let realm: String
    let text: String
}

struct StatData: Decodable {
    let result: [StatGroup]
}

struct StatGroup: Decodable {
    let id: String
    let label: String?
    let entries: [StatEntry]
}

struct StatEntry: Codable, Hashable {
    let id: String
    let text: String
    let type: String?

    func hash(into hasher: inout Hasher) { hasher.combine(id) }
    static func == (lhs: StatEntry, rhs: StatEntry) -> Bool { lhs.id == rhs.id }
}

struct ItemTypeData: Decodable {
    let result: [ItemTypeGroup]
}

struct ItemTypeGroup: Codable {
    let id: String
    let label: String
    let entries: [ItemTypeEntry]
}

struct ItemTypeEntry: Codable {
    let type: String?
    let text: String?
}

// MARK: - Rate Limit Info

struct RateLimitInfo {
    let limit: Int
    let remaining: Int
    let retryAfter: TimeInterval?
}

// MARK: - Trade Client

/// Rate-limited, caching client for the PoE2 trade API.
actor TradeClient {
    private let session: URLSession
    private let cache: CacheStore
    private let userAgent: String

    // API base — configurable for when GGG migrates
    private let baseURL = "https://www.pathofexile.com/api/trade2"

    // Request queue
    private var lastRequestTime: Date = .distantPast
    private let minInterval: TimeInterval = 0.5
    private var inFlightRequests: [String: Task<Data, Error>] = [:]

    // Rate limit state
    private var rateLimitRemaining: Int = 16
    private var rateLimitBanUntil: Date?

    init(cache: CacheStore) {
        self.cache = cache
        self.userAgent = "Poe2Holder/1.0 (macOS; contact: local-dev)"

        let config = URLSessionConfiguration.default
        config.httpAdditionalHeaders = [
            "User-Agent": userAgent,
            "Content-Type": "application/json",
            "Accept": "application/json",
        ]
        config.timeoutIntervalForRequest = 30
        config.timeoutIntervalForResource = 60
        self.session = URLSession(configuration: config)
    }

    /// RFC 3986 unreserved characters only; `.urlQueryAllowed` leaves `+`, `/`, `=` raw and corrupts base64 search ids.
    static func encodeQueryValue(_ value: String) -> String {
        let allowed = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")
        return value.addingPercentEncoding(withAllowedCharacters: allowed) ?? value
    }

    static func encodePathComponent(_ value: String) -> String {
        encodeQueryValue(value)
    }

    static func fetchURL(ids: [String], searchId: String) -> String {
        let idsStr = ids.joined(separator: ",")
        return "https://www.pathofexile.com/api/trade2/fetch/\(idsStr)?query=\(encodeQueryValue(searchId))&realm=poe2"
    }

    // MARK: - Public API

    /// Search for items matching a query
    func search(league: String, query: TradeQuery) async throws -> TradeSearchResult {
        let url = "\(baseURL)/search/poe2/\(Self.encodePathComponent(league))"
        let body = try JSONEncoder().encode(query)
        let data = try await request(method: "POST", url: url, body: body, cacheKey: nil)
        return try JSONDecoder().decode(TradeSearchResult.self, from: data)
    }

    /// Fetch full item listings by IDs
    func fetch(ids: [String], searchId: String) async throws -> [FetchedListing] {
        guard !ids.isEmpty else { return [] }
        precondition(ids.count <= 10, "Max 10 items per fetch")

        let url = Self.fetchURL(ids: ids, searchId: searchId)
        Logger.log("Trade fetch: \(url)")

        let data = try await request(method: "GET", url: url, body: nil, cacheKey: nil)
        let result = try JSONDecoder().decode(TradeFetchResult.self, from: data)
        return result.result
    }

    /// Get available leagues
    func getLeagues() async throws -> [LeagueInfo] {
        let cacheKey = "trade:leagues"
        if let cached: [LeagueInfo] = await cache.get(cacheKey, as: [LeagueInfo].self) {
            return cached
        }
        let url = "\(baseURL)/data/leagues"
        let data = try await request(method: "GET", url: url, body: nil, cacheKey: cacheKey)
        let result = try JSONDecoder().decode(LeagueData.self, from: data)
        let poe2Leagues = result.result.filter { $0.realm == "poe2" }
        await cache.set(cacheKey, value: poe2Leagues, ttl: CacheStore.TTL.tradeData)
        return poe2Leagues
    }

    /// Get all searchable stats/mods with their IDs
    func getStats() async throws -> [StatEntry] {
        let cacheKey = "trade:stats"
        if let cached: [StatEntry] = await cache.get(cacheKey, as: [StatEntry].self) {
            return cached
        }
        let url = "\(baseURL)/data/stats"
        let data = try await request(method: "GET", url: url, body: nil, cacheKey: cacheKey)
        let result = try JSONDecoder().decode(StatData.self, from: data)

        var all: [StatEntry] = []
        for group in result.result {
            all.append(contentsOf: group.entries)
        }
        await cache.set(cacheKey, value: all, ttl: CacheStore.TTL.tradeData)
        return all
    }

    /// Get item types and categories
    func getItemTypes() async throws -> [ItemTypeGroup] {
        let cacheKey = "trade:items"
        if let cached: [ItemTypeGroup] = await cache.get(cacheKey, as: [ItemTypeGroup].self) {
            return cached
        }
        let url = "\(baseURL)/data/items"
        let data = try await request(method: "GET", url: url, body: nil, cacheKey: cacheKey)
        let result = try JSONDecoder().decode(ItemTypeData.self, from: data)
        await cache.set(cacheKey, value: result.result, ttl: CacheStore.TTL.tradeData)
        return result.result
    }

    // MARK: - Private

    private func request(method: String, url: String, body: Data?, cacheKey: String?) async throws -> Data {
        // Coalesce identical in-flight requests; include the body so overlapping POST searches never share a response.
        let requestKey = method + url + (body.map { String(decoding: $0, as: UTF8.self) } ?? "")
        if let existing = inFlightRequests[requestKey] {
            return try await existing.value
        }

        let task = Task<Data, Error> {
            defer { inFlightRequests[requestKey] = nil }

            // Rate limit: minimum interval
            let now = Date()
            let elapsed = now.timeIntervalSince(lastRequestTime)
            if elapsed < minInterval {
                try await Task.sleep(nanoseconds: UInt64((minInterval - elapsed) * 1_000_000_000))
            }

            // Check ban
            if let banUntil = rateLimitBanUntil, banUntil > Date() {
                let wait = banUntil.timeIntervalSinceNow
                throw TradeError.rateLimited(retryAfter: max(wait, 1))
            }

            var req = URLRequest(url: URL(string: url)!)
            req.httpMethod = method
            req.httpBody = body

            lastRequestTime = Date()
            let (data, response) = try await session.data(for: req)

            guard let httpResponse = response as? HTTPURLResponse else {
                throw TradeError.networkError("Invalid response")
            }

            // Parse rate limit headers
            parseRateLimits(httpResponse)

            if httpResponse.statusCode == 429 {
                let retryAfter = TimeInterval(httpResponse.value(forHTTPHeaderField: "Retry-After") ?? "5") ?? 5
                rateLimitBanUntil = Date().addingTimeInterval(retryAfter)
                throw TradeError.rateLimited(retryAfter: retryAfter)
            }

            guard (200...299).contains(httpResponse.statusCode) else {
                let body = String(data: data, encoding: .utf8) ?? ""
                throw TradeError.httpError(httpResponse.statusCode, body)
            }

            return data
        }

        inFlightRequests[requestKey] = task
        return try await task.value
    }

    private func parseRateLimits(_ response: HTTPURLResponse) {
        guard let state = response.value(forHTTPHeaderField: "X-Rate-Limit-Ip-State") else { return }
        let parts = state.components(separatedBy: ":")
        if parts.count >= 1, let current = Int(parts[0]) {
            rateLimitRemaining = max(0, rateLimitRemaining - current)
        }
    }
}

// MARK: - Trade Query Builder

/// Complete trade query structure sent to the API
struct TradeQuery: Encodable {
    let query: QueryBody
    let sort: SortCriteria

    struct QueryBody: Encodable {
        var status: StatusFilter?
        var name: String?
        var type: String?
        var stats: [StatFilterGroup]?
        var filters: TradeFilters?
    }

    struct StatusFilter: Encodable {
        let option: String // "online", "any", etc.
    }

    struct StatFilterGroup: Encodable {
        let type: String // "and", "or", "count", "not"
        var filters: [StatCondition]
        var value: StatCountValue? // only for "count" type
    }

    struct StatCondition: Encodable {
        let id: String
        var value: ValueRange?
        var disabled: Bool
    }

    struct ValueRange: Encodable {
        var min: Double?
        var max: Double?
    }

    struct StatCountValue: Encodable {
        let min: Int
        var max: Int?
    }

    struct TradeFilters: Encodable {
        var type_filters: TypeFilters?
        var equipment_filters: EquipmentFilters?
        var req_filters: ReqFilters?
        var map_filters: MapFilters?
        var misc_filters: MiscFilters?
        var trade_filters: TradePriceFilters?
    }

    struct TypeFilters: Encodable {
        var filters: TypeFilterValues
    }

    struct TypeFilterValues: Encodable {
        var category: OptionFilter?
        var rarity: OptionFilter?
        var ilvl: RangeFilter?
        var quality: RangeFilter?
    }

    struct EquipmentFilters: Encodable {
        var filters: EquipmentFilterValues
    }

    struct EquipmentFilterValues: Encodable {
        var damage: RangeFilter?
        var aps: RangeFilter?
        var crit: RangeFilter?
        var dps: RangeFilter?
        var pdps: RangeFilter?
        var edps: RangeFilter?
        var ar: RangeFilter?
        var ev: RangeFilter?
        var es: RangeFilter?
        var ward: RangeFilter?
        var block: RangeFilter?
        var spirit: RangeFilter?
        var rune_sockets: RangeFilter?
    }

    struct ReqFilters: Encodable {
        var filters: ReqFilterValues
    }

    struct ReqFilterValues: Encodable {
        var lvl: RangeFilter?
        var str: RangeFilter?
        var dex: RangeFilter?
        var int: RangeFilter?
    }

    struct MapFilters: Encodable {
        var filters: MapFilterValues
    }

    struct MapFilterValues: Encodable {
        var map_tier: RangeFilter?
        var map_packsize: RangeFilter?
        var map_iir: RangeFilter?
        var map_bonus: RangeFilter?
        var map_magic_monsters: RangeFilter?
        var map_rare_monsters: RangeFilter?
        var map_revives: RangeFilter?
    }

    struct MiscFilters: Encodable {
        var filters: MiscFilterValues
    }

    struct MiscFilterValues: Encodable {
        var identified: OptionFilter?
        var corrupted: OptionFilter?
        var crafted: OptionFilter?
        var fractured_item: OptionFilter?
        var desecrated: OptionFilter?
        var gem_level: RangeFilter?
        var gem_sockets: RangeFilter?
        var stack_size: RangeFilter?
    }

    struct TradePriceFilters: Encodable {
        var filters: TradePriceFilterValues
    }

    struct TradePriceFilterValues: Encodable {
        var price: PriceFilter?
        var indexed: OptionFilter?
        var sale_type: OptionFilter?
    }

    struct PriceFilter: Encodable {
        var min: Double?
        var max: Double?
        var option: String? // currency id
    }

    struct OptionFilter: Encodable {
        var option: String?
    }

    struct RangeFilter: Encodable, Equatable {
        var min: Double?
        var max: Double?
    }

    struct SortCriteria: Encodable {
        let price: String // "asc" or "desc"
    }
}

// MARK: - Errors

enum TradeError: Error, LocalizedError {
    case rateLimited(retryAfter: TimeInterval)
    case httpError(Int, String)
    case networkError(String)
    case noResults
    case parseError(String)

    var errorDescription: String? {
        switch self {
        case .rateLimited(let retry):
            return "Rate limited. Retry in \(Int(retry))s"
        case .httpError(let code, _):
            return "Trade API error \(code)"
        case .networkError(let msg):
            return msg
        case .noResults:
            return "No matching listings found"
        case .parseError(let msg):
            return "Failed to parse: \(msg)"
        }
    }
}

// MARK: - Convenience

extension TradeQuery {
    /// Default sort: cheapest first
    static func defaultSort() -> SortCriteria {
        SortCriteria(price: "asc")
    }

    static func emptyStatus() -> StatusFilter {
        StatusFilter(option: "any")
    }
}

extension FetchedListing {
    var displayPrice: String {
        guard let price = listing.price, let amount = price.amount, let currency = price.currency else {
            return "No price"
        }
        let fmt = amount.truncatingRemainder(dividingBy: 1) == 0
            ? String(format: "%.0f", amount)
            : String(format: "%.1f", amount)
        return "\(fmt) \(currency)"
    }
}

// MARK: - Environment

private struct TradeClientKey: EnvironmentKey {
    static let defaultValue: TradeClient? = nil
}

extension EnvironmentValues {
    var tradeClient: TradeClient? {
        get { self[TradeClientKey.self] }
        set { self[TradeClientKey.self] = newValue }
    }
}
