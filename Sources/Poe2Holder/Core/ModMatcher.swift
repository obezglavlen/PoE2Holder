import Foundation

/// Maps parsed item mod text to trade API stat IDs.
/// Works by fuzzy-matching mod text against the stat entries from /data/stats.
actor ModMatcher {
    private var stats: [StatEntry] = []
    private var statIndex: [String: [StatEntry]] = [:] // lowercase word → entries
    private var statIDSet: Set<String> = []
    private(set) var isLoaded = false

    /// Load stat entries from the trade API. Must be called before matching.
    func loadStats(_ entries: [StatEntry]) {
        stats = entries
        statIndex = [:]
        statIDSet = Set(entries.map(\.id))
        StatTemplates.shared.update(entries.map(\.text))
        for entry in entries {
            let words = entry.text.lowercased().components(separatedBy: .whitespaces)
            for word in words where word.count >= 2 {
                let trimmed = word.trimmingCharacters(in: CharacterSet.punctuationCharacters)
                guard trimmed.count >= 2 else { continue }
                statIndex[trimmed, default: []].append(entry)
            }
        }
        isLoaded = true
    }

    // MARK: - Public API

    func hasStat(_ id: String) -> Bool { statIDSet.contains(id) }

    func statIDs() -> Set<String> { statIDSet }

    /// Match a single mod to the best stat entry. Returns the stat ID and confidence 0-1.
    func match(_ mod: ParsedItem.Mod, type: ModType = .explicit) -> MatchResult? {
        guard isLoaded else { return nil }

        let searchText = mod.text.lowercased()

        // 1. Exact match on full text
        let exact = stats.first { $0.text.lowercased() == searchText }
        if let e = exact { return MatchResult(statID: e.id, confidence: 1.0, text: e.text) }

        // 2. Find the numeric template: replace numbers with #
        let numericTemplate = replaceNumbersWithHash(searchText)
        var numericFallback: StatEntry?
        for stat in stats where replaceNumbersWithHash(stat.text.lowercased()) == numericTemplate {
            // For explicit mods prefer stats tagged explicit when present.
            if type != .explicit || stat.type == nil || stat.type == "explicit" {
                return MatchResult(statID: stat.id, confidence: 0.95, text: stat.text)
            }
            if numericFallback == nil { numericFallback = stat }
        }
        if let n = numericFallback { return MatchResult(statID: n.id, confidence: 0.95, text: n.text) }

        // 3. Word-level scoring
        let modWords = words(in: searchText)

        guard !modWords.isEmpty else { return nil }

        var bestScore: Double = 0
        var bestStat: StatEntry?
        var bestSizeDiff = Int.max
        var bestWordCount = Int.max

        // Score candidates from the index
        var candidates: Set<StatEntry> = []
        for word in modWords {
            if let matches = statIndex[word] {
                candidates.formUnion(matches)
            }
        }

        // If no word-level matches, try substring
        if candidates.isEmpty {
            for entry in stats {
                let entryText = entry.text.lowercased()
                if entryText.contains(searchText) || searchText.contains(entryText) {
                    candidates.insert(entry)
                }
            }
        }

        for entry in candidates {
            let statText = entry.text.lowercased()
            let statWordCount = words(in: statText).count
            let sizeDiff = abs(statWordCount - modWords.count)
            let score = scoreMatch(statText: statText, modWords: modWords, type: type, statType: entry.type)

            // Prefer the shortest matching entry: break ties by word count closest to the mod's.
            let isBetter: Bool
            if score > bestScore {
                isBetter = true
            } else if score == bestScore, bestStat != nil, score > 0 {
                if sizeDiff != bestSizeDiff {
                    isBetter = sizeDiff < bestSizeDiff
                } else {
                    isBetter = statWordCount < bestWordCount
                }
            } else {
                isBetter = false
            }

            if isBetter {
                bestScore = score
                bestStat = entry
                bestSizeDiff = sizeDiff
                bestWordCount = statWordCount
            }
        }

        guard let best = bestStat, bestScore > 0.3 else { return nil }

        return MatchResult(
            statID: best.id,
            confidence: bestScore,
            text: best.text
        )
    }

    /// Match all mods from a parsed item and return matched + unmatched lists.
    /// When `selectedIndices` is non-nil, only mods at those indices (into `item.allMods`) are matched.
    func matchAll(from item: ParsedItem, selectedIndices: Set<Int>? = nil) -> (matched: [ModMatch], unmatched: [ParsedItem.Mod]) {
        guard isLoaded else { return ([], item.allMods) }

        var matched: [ModMatch] = []
        var unmatched: [ParsedItem.Mod] = []

        let allTypes: [(mods: [ParsedItem.Mod], type: ModType)] = [
            (item.implicitMods, .implicit),
            (item.explicitMods, .explicit),
            (item.craftedMods, .crafted),
            (item.fracturedMods, .fractured),
            (item.enchantMods, .enchant),
            (item.runeMods, .rune),
        ]

        var index = 0
        for (mods, modType) in allTypes {
            for mod in mods {
                let current = index
                index += 1
                if let selectedIndices, !selectedIndices.contains(current) { continue }
                if let result = match(mod, type: modType) {
                    matched.append(ModMatch(mod: mod, result: result, type: modType))
                } else {
                    unmatched.append(mod)
                }
            }
        }

        return (matched, unmatched)
    }

    // MARK: - Private

    private func words(in text: String) -> Set<String> {
        Set(text.components(separatedBy: .whitespaces).map {
            $0.trimmingCharacters(in: CharacterSet.punctuationCharacters)
        }.filter { $0.count >= 2 })
    }

    /// Jaccard-style word overlap: common / union, with a size-difference penalty.
    private func scoreMatch(statText: String, modWords: Set<String>, type: ModType, statType: String?) -> Double {
        let statWords = words(in: statText)
        let common = modWords.intersection(statWords)
        let union = modWords.union(statWords)
        var score = Double(common.count) / Double(max(union.count, 1))

        // Penalize size difference so a long stat that merely contains the mod words loses.
        score -= Double(abs(statWords.count - modWords.count)) * 0.02

        // A stat conditional on "per ..." (e.g. "per blue socketed gem") must not match a plain mod.
        if statWords.contains("per") && !modWords.contains("per") {
            score *= 0.2
        }

        // For explicit mods prefer stats tagged explicit when present.
        if type == .explicit {
            if statType == "explicit" {
                score += 0.05
            } else if statType != nil {
                score -= 0.05
            }
        }

        return min(max(score, 0), 1.0)
    }

    private func replaceNumbersWithHash(_ text: String) -> String {
        let pattern = try? NSRegularExpression(pattern: #"\d+(?:\.\d+)?"#, options: [])
        let range = NSRange(text.startIndex..<text.endIndex, in: text)
        return pattern?.stringByReplacingMatches(in: text, options: [], range: range, withTemplate: "#") ?? text
    }
}

// MARK: - Types

struct MatchResult {
    let statID: String
    let confidence: Double // 0-1
    let text: String // The matched stat entry text from the trade API
}

struct ModMatch: Identifiable {
    let mod: ParsedItem.Mod
    let result: MatchResult
    let type: ModType

    var id: String { result.statID + mod.text }
}

enum ModType: String, CaseIterable {
    case explicit, implicit, crafted, fractured, enchant, rune

    var displayName: String {
        switch self {
        case .explicit: "Explicit"
        case .implicit: "Implicit"
        case .crafted: "Crafted"
        case .fractured: "Fractured"
        case .enchant: "Enchant"
        case .rune: "Rune"
        }
    }
}

extension ParsedItem {
    var allMods: [Mod] {
        implicitMods + explicitMods + craftedMods + fracturedMods + enchantMods + runeMods
    }

    /// Same order as `allMods`, paired with each mod's category.
    var typedMods: [(mod: Mod, type: ModType)] {
        implicitMods.map { ($0, .implicit) }
            + explicitMods.map { ($0, .explicit) }
            + craftedMods.map { ($0, .crafted) }
            + fracturedMods.map { ($0, .fractured) }
            + enchantMods.map { ($0, .enchant) }
            + runeMods.map { ($0, .rune) }
    }
}
