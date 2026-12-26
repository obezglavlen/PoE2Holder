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
        let rates = await fetchSnapshot(league: league)
        guard let pairs = rates else { return nil }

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
                let names = json.compactMap { $0["name"] as? String }
                await cache.set(cacheKey, value: names, ttl: CacheStore.TTL.tradeData)
                return names
            }
        } catch {
            Logger.log("Poe2Scout leagues error: \(error.localizedDescription)")
        }
        return []
    }

    // MARK: - Private

    private func normalizeCurrency(_ c: String) -> String {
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

    private func fetchSnapshot(league: String) async -> [String: Double]? {
        let cacheKey = "poe2scout:snapshot:\(league)"

        if let cached: [String: Double] = await cache.get(cacheKey, as: [String: Double].self) {
            return cached
        }

        do {
            let encoded = league.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? league
            let url = "\(baseURL)/poe2/Leagues/\(encoded)/ExchangeSnapshot"
            let (data, response) = try await session.data(from: URL(string: url)!)

            guard let httpResponse = response as? HTTPURLResponse,
                  (200...299).contains(httpResponse.statusCode) else {
                return nil
            }

            let snapshot = try JSONDecoder().decode(Poe2ScoutExchange.self, from: data)
            let pairs = snapshot.pairs ?? [:]
            await cache.set(cacheKey, value: pairs, ttl: CacheStore.TTL.currencyRates)
            return pairs
        } catch {
            Logger.log("Poe2Scout snapshot error for \(league): \(error.localizedDescription)")
            return nil
        }
    }
}
