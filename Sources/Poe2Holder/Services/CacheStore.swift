import Foundation

/// Simple file-based JSON cache with TTL and size limits.
actor CacheStore {
    private let cacheDir: URL
    private var memoryCache: [String: CacheEntry] = [:]

    private struct CacheEntry {
        let data: Data
        let expiresAt: Date
        let size: Int
    }

    /// Default TTLs in seconds
    struct TTL {
        static let tradeData: TimeInterval = 86_400      // 24h
        static let priceCheck: TimeInterval = 300          // 5 min
        static let currencyRates: TimeInterval = 900        // 15 min
        static let emptyResult: TimeInterval = 120          // 2 min
        static let stats: TimeInterval = 3_600              // 1h
        static let searchResult: TimeInterval = 300          // 5 min
    }

    private static let maxCacheSizeBytes: Int = 50 * 1_024 * 1_024 // 50 MB
    private static let maxEntries: Int = 500

    init() {
        let appSupport = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
        cacheDir = appSupport
            .appendingPathComponent("Poe2Holder")
            .appendingPathComponent("cache")
        try? FileManager.default.createDirectory(at: cacheDir, withIntermediateDirectories: true)
    }

    // MARK: - Public API

    func get<T: Decodable>(_ key: String, as type: T.Type) -> T? {
        if let entry = memoryCache[key] {
            guard entry.expiresAt > Date() else {
                memoryCache[key] = nil
                return nil
            }
            return try? JSONDecoder().decode(type, from: entry.data)
        }

        // Try disk
        let fileURL = cacheDir.appendingPathComponent(sanitizedKey(key))
        guard let attrs = try? FileManager.default.attributesOfItem(atPath: fileURL.path),
              let modDate = attrs[.modificationDate] as? Date,
              let data = try? Data(contentsOf: fileURL) else { return nil }

        // Check embedded expiry
        if let wrapper = try? JSONDecoder().decode(CacheWrapper.self, from: data) {
            guard wrapper.expiresAt > Date() else {
                try? FileManager.default.removeItem(at: fileURL)
                return nil
            }
            let entry = CacheEntry(data: wrapper.payload, expiresAt: wrapper.expiresAt, size: wrapper.payload.count)
            memoryCache[key] = entry
            return try? JSONDecoder().decode(type, from: wrapper.payload)
        }

        // Legacy: no wrapper — use modDate + default TTL
        guard modDate.addingTimeInterval(TTL.tradeData) > Date() else {
            try? FileManager.default.removeItem(at: fileURL)
            return nil
        }
        return try? JSONDecoder().decode(type, from: data)
    }

    func set<T: Encodable>(_ key: String, value: T, ttl: TimeInterval) {
        guard let payload = try? JSONEncoder().encode(value) else { return }
        let expiresAt = Date().addingTimeInterval(ttl)

        // Memory
        let entry = CacheEntry(data: payload, expiresAt: expiresAt, size: payload.count)
        memoryCache[key] = entry
        pruneMemoryIfNeeded()

        // Disk
        let wrapper = CacheWrapper(payload: payload, expiresAt: expiresAt)
        guard let wrapped = try? JSONEncoder().encode(wrapper) else { return }
        let fileURL = cacheDir.appendingPathComponent(sanitizedKey(key))
        try? wrapped.write(to: fileURL, options: .atomic)
        pruneDiskIfNeeded()
    }

    func remove(_ key: String) {
        memoryCache[key] = nil
        try? FileManager.default.removeItem(at: cacheDir.appendingPathComponent(sanitizedKey(key)))
    }

    func clearAll() {
        memoryCache.removeAll()
        try? FileManager.default.removeItem(at: cacheDir)
        try? FileManager.default.createDirectory(at: cacheDir, withIntermediateDirectories: true)
    }

    func hasValid(_ key: String) -> Bool {
        if let entry = memoryCache[key], entry.expiresAt > Date() { return true }
        return false
    }

    func sizeBytes() -> Int {
        let memSize = memoryCache.values.reduce(0) { $0 + $1.size }
        guard let files = try? FileManager.default.contentsOfDirectory(at: cacheDir, includingPropertiesForKeys: [.fileSizeKey]) else {
            return memSize
        }
        let diskSize = files.compactMap { try? $0.resourceValues(forKeys: [.fileSizeKey]).fileSize }.reduce(0, +)
        return memSize + diskSize
    }

    // MARK: - Private

    private func sanitizedKey(_ key: String) -> String {
        let allowed = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "_-."))
        return key.components(separatedBy: allowed.inverted).joined(separator: "_")
    }

    private func pruneMemoryIfNeeded() {
        guard memoryCache.count > Self.maxEntries else { return }
        let sorted = memoryCache.sorted { $0.value.expiresAt < $1.value.expiresAt }
        let toRemove = sorted.prefix(memoryCache.count / 4)
        for (key, _) in toRemove {
            memoryCache[key] = nil
        }
    }

    private func pruneDiskIfNeeded() {
        guard let files = try? FileManager.default.contentsOfDirectory(at: cacheDir, includingPropertiesForKeys: [.fileSizeKey]) else { return }
        let totalSize = files.compactMap { try? $0.resourceValues(forKeys: [.fileSizeKey]).fileSize }.reduce(0, +)
        guard totalSize > Self.maxCacheSizeBytes else { return }

        // Remove oldest files until under limit
        let sorted = files.sorted { url1, url2 in
            let d1 = (try? url1.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? Date.distantPast
            let d2 = (try? url2.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? Date.distantPast
            return d1 < d2
        }
        var removed: Int = 0
        for url in sorted {
            guard totalSize - removed > Self.maxCacheSizeBytes else { break }
            if let size = try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize {
                removed += size
            }
            try? FileManager.default.removeItem(at: url)
        }
    }
}

private struct CacheWrapper: Codable {
    let payload: Data
    let expiresAt: Date
}
