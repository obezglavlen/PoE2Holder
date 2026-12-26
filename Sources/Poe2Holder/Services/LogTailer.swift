import Foundation

/// Tails the PoE2 Client.txt log file for zone/character events.
/// Reads only new lines appended after opening; never loads the whole file.
actor LogTailer {
    struct LogEvent: Equatable {
        let timestamp: Date
        let level: String
        let message: String
    }

    enum ZoneType {
        case town, hideout, map, campaign, unknown
    }

    private let logPath: String
    private var fileHandle: FileHandle?
    private var lastPosition: UInt64 = 0
    private var isRunning = false

    // Parsed state
    private(set) var currentZone: String?
    private(set) var zoneType: ZoneType = .unknown
    private(set) var currentLeague: String?
    private(set) var characterName: String?

    private let knownTowns: Set<String> = [
        "Lioneye's Watch", "Clearfell", "The Forest Encampment",
        "The Sarn Encampment", "Highgate", "Overseer's Tower",
        "The Bridge Encampment", "Oriath", "Karui Shores",
        "The Ardura Caravan", "Ziggurat Encampment",
    ]

    init(logPath: String) {
        self.logPath = logPath
    }

    /// Opens the log file and seeks to the end. Returns true on success.
    func start() -> Bool {
        guard FileManager.default.fileExists(atPath: logPath) else { return false }

        fileHandle = FileHandle(forReadingAtPath: logPath)
        guard let handle = fileHandle else { return false }

        // Seek to end
        do {
            try handle.seekToEnd()
            lastPosition = try handle.offset()
        } catch {
            return false
        }

        isRunning = true
        return true
    }

    /// Reads any new lines appended since last call. Returns parsed events.
    func readNewLines() -> [LogEvent] {
        guard let handle = fileHandle, isRunning else { return [] }

        var events: [LogEvent] = []

        // Check if file was truncated (handle file size going backwards)
        let currentSize: UInt64
        do {
            currentSize = try handle.seekToEnd()
        } catch {
            return []
        }

        if currentSize < lastPosition {
            // File truncated — reset to beginning
            do {
                try handle.seek(toOffset: 0)
                lastPosition = 0
            } catch {
                return []
            }
        } else if currentSize == lastPosition {
            return [] // No new data
        }

        // Read new data
        do {
            try handle.seek(toOffset: lastPosition)
            let newData = handle.readData(ofLength: Int(currentSize - lastPosition))
            lastPosition = currentSize

            guard let text = String(data: newData, encoding: .utf8) else { return [] }

            for line in text.components(separatedBy: "\n") {
                guard let event = parseLine(line.trimmingCharacters(in: .whitespacesAndNewlines)) else { continue }
                events.append(event)
                processEvent(event)
            }
        } catch {
            // Seek/read failed — ignore this cycle
        }

        return events
    }

    func stop() {
        isRunning = false
        fileHandle = nil
    }

    // MARK: - Private parsing

    private func parseLine(_ line: String) -> LogEvent? {
        guard !line.isEmpty else { return nil }

        // Expected format: 2026/12/26 14:23:45 12345678 abc [INFO Client 1234] message
        // We parse the timestamp and the message after the bracket

        // Find the closing bracket
        guard let bracketEnd = line.firstIndex(of: "]") else {
            // Try relaxed: just timestamp + message
            return parseRelaxed(line)
        }

        let prefix = String(line[..<bracketEnd])
        let message = String(line[line.index(after: bracketEnd)...]).trimmingCharacters(in: .whitespaces)

        // Parse timestamp from prefix
        let parts = prefix.components(separatedBy: " ")
        guard parts.count >= 2 else { return nil }

        let dateStr = parts[0] + " " + parts[1]
        let formatter = DateFormatter()
        formatter.dateFormat = "yyyy/MM/dd HH:mm:ss"
        formatter.locale = Locale(identifier: "en_US_POSIX")

        guard let timestamp = formatter.date(from: dateStr) else { return nil }

        // Log level: look for INFO, WARN, DEBUG, ERR
        var level = "INFO"
        if prefix.contains("[WARN") { level = "WARN" }
        else if prefix.contains("[DEBUG") { level = "DEBUG" }
        else if prefix.contains("[ERR") { level = "ERR" }

        return LogEvent(timestamp: timestamp, level: level, message: message)
    }

    private func parseRelaxed(_ line: String) -> LogEvent? {
        // Try to find a timestamp at the start
        let pattern = try? NSRegularExpression(pattern: #"^(\d{4}/\d{2}/\d{2} \d{2}:\d{2}:\d{2})"#, options: [])
        guard let match = pattern?.firstMatch(in: line, options: [], range: NSRange(location: 0, length: line.count)),
              let range = Range(match.range(at: 1), in: line) else { return nil }

        let dateStr = String(line[range])
        let formatter = DateFormatter()
        formatter.dateFormat = "yyyy/MM/dd HH:mm:ss"
        formatter.locale = Locale(identifier: "en_US_POSIX")
        guard let timestamp = formatter.date(from: dateStr) else { return nil }

        let remaining = String(line[range.upperBound...]).trimmingCharacters(in: .whitespaces)
        return LogEvent(timestamp: timestamp, level: "INFO", message: remaining)
    }

    private func processEvent(_ event: LogEvent) {
        let msg = event.message

        // Zone detection: "You have entered X"
        if let zoneMatch = extractZone(from: msg) {
            currentZone = zoneMatch
            zoneType = classifyZone(zoneMatch)
        }

        // League detection: "Character name is X in league Y"
        if let leagueMatch = extractLeague(from: msg) {
            currentLeague = leagueMatch
        }

        // Character detection: "X is now level N"
        if let charMatch = extractCharacter(from: msg) {
            characterName = charMatch
        }
    }

    private func extractZone(from message: String) -> String? {
        let prefix = "You have entered "
        guard message.hasPrefix(prefix) else { return nil }
        let zone = String(message.dropFirst(prefix.count))
        return zone.isEmpty ? nil : zone
    }

    private func extractLeague(from message: String) -> String? {
        // "Character name is X in league Y"
        // Also: "login: name@account" often precedes league info
        guard let range = message.range(of: " in league ") else { return nil }
        let after = String(message[range.upperBound...])
        let parts = after.components(separatedBy: " ")
        return parts.first(where: { !$0.isEmpty })
    }

    private func extractCharacter(from message: String) -> String? {
        guard let range = message.range(of: " is now level ") else { return nil }
        return String(message[..<range.lowerBound])
    }

    private func classifyZone(_ zone: String) -> ZoneType {
        let lower = zone.lowercased()
        if lower.contains("hideout") { return .hideout }
        if knownTowns.contains(where: { zone.localizedCaseInsensitiveContains($0) }) { return .town }
        if lower.contains("map") || lower.contains("waystone") { return .map }
        // Heuristic: short zone names after campaign are often maps
        return .campaign
    }
}
