import Foundation

/// Known trade-stat text templates (from `/api/trade2/data/stats` plus a small built-in set).
/// Used to decide whether adjacent clipboard lines are one wrapped modifier or separate mods.
final class StatTemplates: @unchecked Sendable {
    static let shared = StatTemplates()

    private let lock = NSLock()
    private var templates: Set<String>

    private init() {
        templates = Self.builtin
    }

    /// Merge stat texts fetched from the trade API.
    func update(_ texts: [String]) {
        let normalized = texts.map(Self.normalize)
        lock.lock()
        templates.formUnion(normalized)
        lock.unlock()
    }

    func matches(_ text: String) -> Bool {
        let key = Self.normalize(text)
        lock.lock()
        defer { lock.unlock() }
        return templates.contains(key)
    }

    /// Split clipboard mod lines into modifiers. Lines are joined only when the joined text matches
    /// a known stat template and the lines do not each match on their own (a wrapped modifier).
    func segment(_ lines: [String]) -> [[String]] {
        let count = lines.count
        guard count > 1 else { return lines.map { [$0] } }

        // Hybrid mods: every line is a complete stat on its own.
        if lines.allSatisfy({ matches($0) }) {
            return lines.map { [$0] }
        }

        // Find the partition with the fewest segments where every segment matches a stat template.
        var best = [Int](repeating: Int.max, count: count + 1)
        var previous = [Int](repeating: -1, count: count + 1)
        best[0] = 0
        for start in 0..<count where best[start] != Int.max {
            for end in (start + 1)...count {
                let joined = lines[start..<end].joined(separator: " ")
                if matches(joined), best[start] + 1 < best[end] {
                    best[end] = best[start] + 1
                    previous[end] = start
                }
            }
        }

        if best[count] != Int.max {
            var segments: [[String]] = []
            var end = count
            while end > 0 {
                let start = previous[end]
                segments.append(Array(lines[start..<end]))
                end = start
            }
            return segments.reversed()
        }

        // Unknown stats (templates not loaded yet): only join when a known template matches.
        var result: [[String]] = []
        var index = 0
        while index < count {
            if matches(lines[index]) {
                result.append([lines[index]])
                index += 1
                continue
            }
            var joined = false
            if index + 1 < count {
                for end in (index + 2)...count {
                    if matches(lines[index..<end].joined(separator: " ")) {
                        result.append(Array(lines[index..<end]))
                        index = end
                        joined = true
                        break
                    }
                }
            }
            if !joined {
                result.append([lines[index]])
                index += 1
            }
        }
        return result
    }

    // MARK: - Normalization

    /// Lowercase, numbers → #, drop leading +/- on numbers, collapse whitespace.
    static func normalize(_ text: String) -> String {
        var value = text.lowercased()
        value = value.replacingOccurrences(of: #"\d+(?:\.\d+)?"#, with: "#", options: .regularExpression)
        value = value.replacingOccurrences(of: "+#", with: "#")
        value = value.replacingOccurrences(of: "-#", with: "#")
        value = value.replacingOccurrences(of: "—", with: "-")
        value = value.replacingOccurrences(of: #"\s+"#, with: " ", options: .regularExpression)
        value = value.trimmingCharacters(in: .whitespacesAndNewlines)
        value = value.trimmingCharacters(in: CharacterSet(charactersIn: "."))
        return value
    }

    /// Built-in fallback for the most common wrapped modifier before trade stats finish loading.
    private static let builtin: Set<String> = [
        normalize("Ambushing Hits with this Weapon inflict Corrupted Blood on Hit equal to #% of Damage dealt"),
    ]
}
