import Foundation

// MARK: - Models

struct CurrencySnapshot: Decodable {
    let baseCurrencyId: String?
    let pairs: [CurrencyPair]?
}

struct CurrencyPair: Decodable {
    let id: String?
    let currencyOne: CurrencyBrief?
    let currencyTwo: CurrencyBrief?
    let value: Double?
    let volume: Double?
}

struct CurrencyBrief: Decodable {
    let id: String?
    let name: String?
    let icon: String?
}

struct ExchangeSnapshot: Decodable {
    let pairs: [String: Double]?
}

// Convenience: decoded from the /ExchangeSnapshot endpoint
struct Poe2ScoutExchange: Decodable {
    let id: String?
    let pairs: [String: Double]?
}

/// One row of `/poe2/Leagues/{league}/ReferenceCurrencies`. `RelativePrice` is in the league's base currency.
struct Poe2ScoutReferenceCurrency: Decodable {
    let apiId: String
    let relativePrice: Double

    enum CodingKeys: String, CodingKey {
        case apiId = "ApiId"
        case relativePrice = "RelativePrice"
    }
}

/// Rate: how much of the target currency 1 unit of the source is worth.
/// e.g., 1 Divine = 180 Chaos
struct ExchangeRate {
    let source: String
    let target: String
    let rate: Double
    let lastUpdated: Date
}

// MARK: - Client

/// Fetches live PoE2 currency exchange rates from Poe2Scout.
/// No API key required for the public endpoints.
actor Poe2ScoutClient {
    private let session: URLSession
    private let cache: CacheStore
    private let baseURL = "https://api.poe2scout.com"

    // Failure backoff and in-flight coalescing for snapshots, keyed by league.
    private var snapshotFailureUntil: [String: Date] = [:]
    private var inFlightSnapshots: [String: Task<[String: Double]?, Never>] = [:]
    private let snapshotFailureBackoff: TimeInterval = 30

    init(cache: CacheStore) {
        self.cache = cache
        let config = URLSessionConfiguration.default
        config.httpAdditionalHeaders = [
            "User-Agent": "Poe2Holder/1.0",
            "Accept": "application/json",
        ]
        config.timeoutIntervalForRequest = 15
        self.session = URLSession(configuration: config)
    }

    // MARK: - Public API

    /// Get the chaos-equivalent value of a price entry.
    /// Returns nil if the currency isn't recognized or the rate is unavailable.
    func chaosEquivalent(amount: Double, currency: String, league: String = "Standard") async -> Double? {
        let rate = await rateToChaos(currency: currency.lowercased(), league: league)
        guard let r = rate else { return nil }
        return amount * r
    }

    /// Get the divine orb equivalent
    func divineEquivalent(amount: Double, currency: String, league: String = "Standard") async -> Double? {
        let rate = await rateToDivine(currency: currency.lowercased(), league: league)
        guard let r = rate else { return nil }
        return amount * r
    }

    /// Get exchange rate from one currency to another
    func exchangeRate(from source: String, to target: String, league: String = "Standard") async -> Double? {
        guard let pairs = await fetchSnapshot(league: league) else { return nil }
        return rate(from: source, to: target, pairs: pairs)
    }

    /// Convert an amount to chaos using a snapshot fetched via `fetchSnapshot(league:)`.
    nonisolated func convertChaos(amount: Double, currency: String, using pairs: [String: Double]) -> Double? {
        let c = normalizeCurrency(currency.lowercased())
        if c == "chaos" { return amount }
        guard let r = rate(from: c, to: "chaos", pairs: pairs) else { return nil }
        return amount * r
    }

    /// Look up one currency-to-currency rate inside an already-fetched snapshot.
    nonisolated private func rate(from source: String, to target: String, pairs: [String: Double]) -> Double? {
        let src = normalizeCurrency(source.lowercased())
        let dst = normalizeCurrency(target.lowercased())

        // Direct pair
        let directKey = "\(src)->\(dst)"
        if let rate = pairs[directKey] { return rate }

        // Reverse pair
        let reverseKey = "\(dst)->\(src)"
        if let rate = pairs[reverseKey], rate != 0 { return 1.0 / rate }

        // Triangular via chaos
        if src != "chaos" && dst != "chaos" {
            if let toChaos = pairs["\(src)->chaos"],
               let fromChaos = pairs["chaos->\(dst)"] {
                return toChaos * fromChaos
            }
        }

        return nil
    }

    /// Fetch all league names for PoE2 realm
    func getLeagues() async -> [String] {
        let cacheKey = "poe2scout:leagues"
        if let cached: [String] = await cache.get(cacheKey, as: [String].self) {
            return cached
        }

        do {
            let url = "\(baseURL)/poe2/Leagues"
            let (data, _) = try await session.data(from: URL(string: url)!)
            if let json = try JSONSerialization.jsonObject(with: data) as? [[String: Any]] {
                // The API uses "Value" today; "name" is the older key.
                let names = json.compactMap { ($0["name"] ?? $0["Value"]) as? String }
                await cache.set(cacheKey, value: names, ttl: CacheStore.TTL.tradeData)
                return names
            }
        } catch {
            Logger.log("Poe2Scout leagues error: \(error.localizedDescription)")
        }
        return []
    }

    // MARK: - Private

    // shortcut: Poe2Scout's /ReferenceCurrencies only returns exalted, chaos, divine.
    // Currencies beyond these (alch, regal, vaal, annul, mirror, aug, transmute)
    // will have no chaos conversion until we fetch /Items too.
    nonisolated private func normalizeCurrency(_ c: String) -> String {
        let map: [String: String] = [
            "exalted orb": "exalted", "exalted": "exalted",
            "divine orb": "divine", "divine": "divine",
            "chaos orb": "chaos", "chaos": "chaos",
            "orb of alchemy": "alch", "alch": "alch",
            "orb of augmentation": "aug", "aug": "aug",
            "orb of transmutation": "transmute", "transmute": "transmute",
            "regal orb": "regal", "regal": "regal",
            "vaal orb": "vaal", "vaal": "vaal",
            "orb of annulment": "annul", "annul": "annul",
            "mirror of kalandra": "mirror", "mirror": "mirror",
            "exalted_divine": "divine",
        ]
        return map[c] ?? c
    }

    private func rateToChaos(currency: String, league: String) async -> Double? {
        let c = normalizeCurrency(currency)
        if c == "chaos" { return 1.0 }
        return await exchangeRate(from: c, to: "chaos", league: league)
    }

    private func rateToDivine(currency: String, league: String) async -> Double? {
        let c = normalizeCurrency(currency)
        if c == "divine" { return 1.0 }
        return await exchangeRate(from: c, to: "divine", league: league)
    }

    /// Build exchange pairs from raw reference-currency rows.
    /// Each row's relative price is in the league's base currency; `source->target` is
    /// how many target units one source unit is worth.
    static func buildSnapshotPairs(from refs: [Poe2ScoutReferenceCurrency]) -> [String: Double] {
        let entries = refs.filter { $0.relativePrice > 0 }
        var pairs: [String: Double] = [:]
        for source in entries {
            for target in entries where target.apiId != source.apiId {
                pairs["\(source.apiId.lowercased())->\(target.apiId.lowercased())"] =
                    source.relativePrice / target.relativePrice
            }
        }
        return pairs
    }

    /// Exchange-rate snapshot for `league`, or nil if unavailable.
    /// Cached results win; failures are remembered briefly and concurrent calls share one request.
    func fetchSnapshot(league: String) async -> [String: Double]? {
        let cacheKey = "poe2scout:snapshot:\(league)"

        if let cached: [String: Double] = await cache.get(cacheKey, as: [String: Double].self) {
            return cached
        }
        if let failureUntil = snapshotFailureUntil[league], failureUntil > Date() {
            return nil
        }
        if let existing = inFlightSnapshots[league] {
            return await existing.value
        }

        let task = Task<[String: Double]?, Never> {
            defer { inFlightSnapshots[league] = nil }

            do {
                let encoded = league.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? league
                let url = "\(baseURL)/poe2/Leagues/\(encoded)/ReferenceCurrencies"
                let (data, response) = try await session.data(from: URL(string: url)!)

                guard let httpResponse = response as? HTTPURLResponse,
                      (200...299).contains(httpResponse.statusCode) else {
                    snapshotFailureUntil[league] = Date().addingTimeInterval(snapshotFailureBackoff)
                    return nil
                }

                // The live API exposes relative prices rather than a precomputed pair map, so derive every cross rate.
                // shortcut: /ReferenceCurrencies only returns exalted, chaos, divine. Other currencies
                // (alch, regal, vaal, annul, mirror, aug, transmute) need /Items too for chaos conversion.
                let currencies = try JSONDecoder().decode([Poe2ScoutReferenceCurrency].self, from: data)
                let pairs = Poe2ScoutClient.buildSnapshotPairs(from: currencies)
                await cache.set(cacheKey, value: pairs, ttl: CacheStore.TTL.currencyRates)
                return pairs
            } catch {
                snapshotFailureUntil[league] = Date().addingTimeInterval(snapshotFailureBackoff)
                Logger.log("Poe2Scout snapshot error for \(league): \(error.localizedDescription)")
                return nil
            }
        }

        inFlightSnapshots[league] = task
        return await task.value
    }
}
