import Foundation

// MARK: - Parsed Item Model

struct ParsedItem: Equatable {
    let rarity: Rarity
    let name: String
    let baseType: String
    var itemClass: String? = nil
    var itemLevel: Int?
    var quality: Int?
    var corrupted: Bool
    var identified: Bool

    // Properties (armour, weapon stats, etc.)
    var properties: [ItemProperty] = []
    // Requirements
    var requirements: [ItemProperty] = []
    // Mods
    var implicitMods: [Mod] = []
    var explicitMods: [Mod] = []
    var craftedMods: [Mod] = []
    var enchantMods: [Mod] = []
    var fracturedMods: [Mod] = []
    var runeMods: [Mod] = []
    var corruptedMods: [Mod] = []

    // Waystone specific
    var waystoneTier: Int?
    var waystoneAreaLevel: Int?
    var waystoneMonsterLevel: Int?
    var waystoneQuantity: Int?
    var waystoneRarity: Int?
    var waystonePackSize: Int?
    var waystoneMonsterRarity: Int?
    var waystoneMonsterEffectiveness: Int?
    var waystoneRevives: Int?
    var waystoneDropChance: Int?

    // Gem specific
    var gemLevel: Int?
    var gemMaxLevel: Int?

    // Calculated
    var dps: Double?
    var physicalDPS: Double?
    var elementalDPS: Double?
    var armour: Int?
    var evasion: Int?
    var energyShield: Int?
    var blockChance: Int?
    var ward: Int?
    var spirit: Int?
    var attacksPerSecond: Double?
    var critChance: Double?
    var physicalDamageMin: Int?
    var physicalDamageMax: Int?
    var elementalDamageMin: Int?
    var elementalDamageMax: Int?

    enum Rarity: String, Equatable {
        case normal = "Normal"
        case magic = "Magic"
        case rare = "Rare"
        case unique = "Unique"
        case currency = "Currency"
        case gem = "Gem"
        case waystone = "Waystone"
        case unknown
    }

    struct Mod: Equatable, Hashable {
        let text: String
        let tier: Int?
        var values: [Double] = []

        func hash(into hasher: inout Hasher) { hasher.combine(text) }
        static func == (lhs: Mod, rhs: Mod) -> Bool { lhs.text == rhs.text }
    }
}

extension ItemProperty: Equatable {
    static func == (lhs: ItemProperty, rhs: ItemProperty) -> Bool {
        lhs.name == rhs.name && lhs.values == rhs.values
            && lhs.displayMode == rhs.displayMode && lhs.type == rhs.type
    }
}

// MARK: - Parser

enum ItemParser {

    // MARK: - Public

    /// Parse clipboard text from the game. Returns nil if it doesn't look like a PoE2 item.
    static func parse(_ rawText: String) -> ParsedItem? {
        let lines = rawText.components(separatedBy: .newlines)
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }

        guard lines.count >= 2 else { return nil }

        // Split into sections on "--------" separator lines.
        var sections: [[String]] = []
        var current: [String] = []
        for line in lines {
            if isSeparator(line) {
                if !current.isEmpty {
                    sections.append(current)
                    current = []
                }
            } else {
                current.append(line)
            }
        }
        if !current.isEmpty { sections.append(current) }

        guard let header = sections.first,
              let (rarity, name, baseType, consumed) = parseItemClass(header) else { return nil }

        var item = ParsedItem(
            rarity: rarity,
            name: name,
            baseType: baseType,
            corrupted: false,
            identified: true
        )

        if let firstLine = header.first, firstLine.hasPrefix("Item Class:") {
            let value = String(firstLine.dropFirst(11)).trimmingCharacters(in: .whitespaces)
            if !value.isEmpty { item.itemClass = value }
        }

        // Anything left in the header block (e.g. a direct "Waystone (Tier 1)" copy).
        for line in header.dropFirst(consumed) {
            parseSection(&item, lines: [line])
        }
        for section in sections.dropFirst() {
            parseSection(&item, lines: section)
        }

        if item.rarity == .waystone, item.waystoneTier == nil {
            item.waystoneTier = firstInt(in: item.name, pattern: #"\(Tier:?\s*(\d+)\)"#)
                ?? firstInt(in: item.baseType, pattern: #"\(Tier:?\s*(\d+)\)"#)
        }

        calculateDerived(&item)
        return item
    }

    // MARK: - Section Detection

    private enum Section {
        case header, properties, requirements, mods, unknown
    }

    private enum ModCategory {
        case implicit, explicit, crafted, enchant, fractured, rune, corrupted
    }

    private static let propertyNames: Set<String> = [
        "quality", "physical damage", "elemental damage", "fire damage", "cold damage",
        "lightning damage", "chaos damage", "critical hit chance", "critical strike chance",
        "attacks per second", "reload time", "armour", "evasion rating", "evasion",
        "energy shield", "ward", "runic ward", "block chance", "chance to block",
        "spirit", "waystone tier", "waystone drop chance", "area level", "charm slots",
        "sockets", "rune", "limited to", "radius", "stack size", "level",
        "monster level", "revives available", "item rarity", "item quantity",
        "pack size", "monster rarity", "monster effectiveness",
    ]

    private static let requirementNames: Set<String> = [
        "level", "str", "dex", "int", "strength", "dexterity", "intelligence",
    ]

    private static func isSeparator(_ line: String) -> Bool {
        line.count >= 3 && line.allSatisfy { $0 == "-" }
    }

    private static func splitProperty(_ line: String) -> (name: String, value: String)? {
        guard let colon = line.firstIndex(of: ":") else { return nil }
        let name = line[..<colon].trimmingCharacters(in: .whitespaces)
        let value = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty, !value.isEmpty else { return nil }
        return (name, value)
    }

    private static func isPropertyLine(_ line: String) -> Bool {
        guard let (name, _) = splitProperty(line) else { return false }
        let lower = name.lowercased()
        return propertyNames.contains(lower) || lower.hasPrefix("quality (")
    }

    private static func isRequirementLine(_ line: String) -> Bool {
        guard let (name, _) = splitProperty(line) else { return false }
        return requirementNames.contains(name.lowercased())
    }

    private static func isFlagLine(_ line: String) -> Bool {
        ["Corrupted", "Twice Corrupted", "Unidentified", "Mirrored", "Sanctified"].contains(line)
    }

    private static func detectSection(_ lines: [String]) -> Section {
        guard let first = lines.first else { return .unknown }

        if first.hasPrefix("Requirements:") || first.hasPrefix("Requires:") { return .requirements }
        if first.hasPrefix("Item Level:") { return .header }
        if lines.allSatisfy({ isFlagLine($0) }) { return .header }
        if lines.contains(where: { isPropertyLine($0) }) {
            // "Level:" alone is a gem property; alongside Str/Dex/Int it is a requirements block.
            if lines.contains(where: { isRequirementLine($0) && !isPropertyLine($0) }) { return .requirements }
            return .properties
        }
        if lines.allSatisfy({ isRequirementLine($0) }) { return .requirements }
        return .mods
    }

    // MARK: - First line parsing

    private static func parseItemClass(_ lines: [String]) -> (ParsedItem.Rarity, String, String, Int)? {
        var index = 0
        var itemClass = ""

        if index < lines.count, lines[index].hasPrefix("Item Class:") {
            itemClass = String(lines[index].dropFirst(11)).trimmingCharacters(in: .whitespaces)
            index += 1
        }

        var rarity: ParsedItem.Rarity?
        if index < lines.count, lines[index].hasPrefix("Rarity:") {
            let rarityStr = String(lines[index].dropFirst(7)).trimmingCharacters(in: .whitespaces)
            rarity = ParsedItem.Rarity(rawValue: rarityStr) ?? .unknown
            index += 1
        }

        let nameLines = Array(lines[index...])
        guard let first = nameLines.first else { return nil }

        guard var resolved = rarity else {
            // Direct item line: "Waystone (Tier 1)"
            if first.hasPrefix("Waystone") || itemClass == "Waystones" {
                return (.waystone, first, first, index + 1)
            }
            if itemClass.contains("Gem") {
                return (.gem, first, first, index + 1)
            }
            // No Rarity line: "Item Name" followed by "Base Type"
            guard nameLines.count >= 2 else { return nil }
            return (.unique, nameLines[0], nameLines[1], index + 2)
        }

        let hasNameAndBase = resolved == .rare || resolved == .unique

        if itemClass == "Waystones" {
            resolved = .waystone
        } else if itemClass.contains("Gem"), resolved == .normal || resolved == .magic || resolved == .unknown {
            resolved = .gem
        }

        guard resolved != .unknown else { return nil }

        // Rare and unique items have separate name and base type lines.
        if hasNameAndBase, nameLines.count >= 2 {
            return (resolved, nameLines[0], nameLines[1], index + 2)
        }

        return (resolved, first, first, index + 1)
    }

    // MARK: - Section parsing

    private static func parseSection(_ item: inout ParsedItem, lines: [String]) {
        switch detectSection(lines) {
        case .header:
            parseHeader(&item, lines: lines)
        case .properties:
            parseProperties(&item, lines: lines)
        case .requirements:
            parseRequirements(&item, lines: lines)
        case .mods:
            parseMods(&item, lines: lines)
        case .unknown:
            break
        }
    }

    private static func parseHeader(_ item: inout ParsedItem, lines: [String]) {
        for line in lines {
            if line.hasPrefix("Item Level:") {
                item.itemLevel = Int(cleanValue(String(line.dropFirst(11))))
            } else if line == "Corrupted" || line == "Twice Corrupted" {
                item.corrupted = true
            } else if line == "Unidentified" {
                item.identified = false
            } else if isPropertyLine(line) {
                parseProperties(&item, lines: [line])
            } else if isRequirementLine(line) {
                parseRequirements(&item, lines: [line])
            }
        }
    }

    private static func parseProperties(_ item: inout ParsedItem, lines: [String]) {
        for line in lines {
            if line.hasPrefix("Item Level:") {
                item.itemLevel = Int(cleanValue(String(line.dropFirst(11))))
                continue
            }
            if line == "Corrupted" || line == "Twice Corrupted" {
                item.corrupted = true
                continue
            }
            if line == "Unidentified" {
                item.identified = false
                continue
            }
            guard let (name, rawValue) = splitProperty(line) else {
                parseMods(&item, lines: [line])
                continue
            }

            let lower = name.lowercased()
            guard propertyNames.contains(lower) || lower.hasPrefix("quality (") else {
                parseMods(&item, lines: [line])
                continue
            }

            if lower == "level", item.rarity == .gem {
                let levelText = cleanValue(rawValue).components(separatedBy: .whitespaces).first ?? ""
                if let level = Int(levelText) {
                    item.gemLevel = level
                    if rawValue.contains("(Max)") { item.gemMaxLevel = level }
                }
            }

            let value = cleanValue(rawValue)
            let values = value.components(separatedBy: ",").map { $0.trimmingCharacters(in: .whitespaces) }
            item.properties.append(ItemProperty(name: name, values: values.map { [$0] }, displayMode: nil, type: nil))

            switch lower {
            case "quality":
                item.quality = Int(parseSingleValue(value))
            case "waystone tier":
                item.waystoneTier = Int(parseSingleValue(value))
            case "area level":
                item.waystoneAreaLevel = Int(parseSingleValue(value))
            case "monster level":
                item.waystoneMonsterLevel = Int(parseSingleValue(value))
            case "revives available":
                item.waystoneRevives = Int(parseSingleValue(value))
            case "item rarity":
                item.waystoneRarity = Int(parseSingleValue(value))
            case "item quantity":
                item.waystoneQuantity = Int(parseSingleValue(value))
            case "pack size":
                item.waystonePackSize = Int(parseSingleValue(value))
            case "monster rarity":
                item.waystoneMonsterRarity = Int(parseSingleValue(value))
            case "monster effectiveness":
                item.waystoneMonsterEffectiveness = Int(parseSingleValue(value))
            case "waystone drop chance":
                item.waystoneDropChance = Int(parseSingleValue(value))
            default:
                break
            }
        }
    }

    private static func parseRequirements(_ item: inout ParsedItem, lines: [String]) {
        for line in lines {
            if line.hasPrefix("Requirements:") || line.hasPrefix("Requires:") { continue }
            guard let (name, rawValue) = splitProperty(line) else { continue }
            let value = cleanValue(rawValue)
            let values = value.components(separatedBy: ",").map { $0.trimmingCharacters(in: .whitespaces) }
            item.requirements.append(ItemProperty(name: name, values: values.map { [$0] }, displayMode: nil, type: nil))
        }
    }

    private struct RawModGroup {
        var tier: Int?
        var category: ModCategory?
        var lines: [String] = []
        var isHeaderGroup: Bool = false
    }

    private static func parseMods(_ item: inout ParsedItem, lines: [String]) {
        var groups: [RawModGroup] = []
        var openHeaderIndex: Int?
        var pendingTier: Int?
        var pendingCategory: ModCategory?
        var skippingReminder = false

        for line in lines {
            if skippingReminder {
                if line.hasSuffix(")") { skippingReminder = false }
                continue
            }

            if isFlavorLine(line) {
                openHeaderIndex = nil
                continue
            }

            // Advanced copy modifier header: { Prefix Modifier "Hale" (Tier: 3) — Life }
            if line.hasPrefix("{") && line.hasSuffix("}") {
                pendingTier = firstInt(in: line, pattern: #"\(Tier:\s*(\d+)\)"#)
                pendingCategory = category(fromAdvancedHeader: line)
                groups.append(RawModGroup(tier: pendingTier, category: pendingCategory, lines: [], isHeaderGroup: true))
                openHeaderIndex = groups.count - 1
                continue
            }

            // Reminder text lines are wrapped in parentheses.
            if line.hasPrefix("(") {
                if !line.hasSuffix(")") { skippingReminder = true }
                continue
            }

            if line == "Corrupted" || line == "Twice Corrupted" {
                item.corrupted = true
                openHeaderIndex = nil
                continue
            }
            if line == "Unidentified" {
                item.identified = false
                openHeaderIndex = nil
                continue
            }
            if line.hasPrefix("Item Level:") {
                item.itemLevel = Int(cleanValue(String(line.dropFirst(11))))
                openHeaderIndex = nil
                continue
            }
            if let headerCategory = sectionHeaderCategory(line) {
                pendingCategory = headerCategory
                openHeaderIndex = nil
                continue
            }
            if isPropertyLine(line) {
                parseProperties(&item, lines: [line])
                openHeaderIndex = nil
                continue
            }

            var text = line
            var modCategory = pendingCategory

            // Trailing tag, e.g. "+24% to Cold Resistance (rune)".
            if let tag = trailingTag(text) {
                let suffix = "(\(tag))"
                text = String(text.dropLast(suffix.count)).trimmingCharacters(in: .whitespaces)
                modCategory = category(forTag: tag) ?? modCategory
            }

            // Tier annotation on the mod line: "text (Tier: N)".
            var tier = pendingTier
            if let range = text.range(of: #"\(Tier:\s*\d+\)"#, options: .regularExpression) {
                tier = firstInt(in: String(text[range]), pattern: #"(\d+)"#)
                text.removeSubrange(range)
                text = text.trimmingCharacters(in: .whitespaces)
            }

            // Strip advanced-copy roll ranges: "+78(70-84) to maximum Life" -> "+78 to maximum Life".
            text = text.replacingOccurrences(
                of: #"(?<=\d)\(-?\d+(?:\.\d+)?(?:--?\d+(?:\.\d+)?)?\)"#,
                with: "",
                options: .regularExpression
            )
            text = text
                .replacingOccurrences(of: " — Unscalable Value", with: "")
                .replacingOccurrences(of: " - Unscalable Value", with: "")
                .trimmingCharacters(in: .whitespaces)

            guard !text.isEmpty else { continue }

            if modCategory == nil, text.hasPrefix("Grants Skill:") {
                modCategory = .implicit
            }

            if let index = openHeaderIndex {
                groups[index].lines.append(text)
                if let modCategory { groups[index].category = modCategory }
                if let tier { groups[index].tier = tier }
            } else {
                groups.append(RawModGroup(
                    tier: tier,
                    category: modCategory ?? .explicit,
                    lines: [text],
                    isHeaderGroup: false
                ))
            }
        }

        // Resolve wrapped lines vs separate mods using known trade stat templates.
        // A header group can contain one wrapped mod (Bloodletting Dagger) or several hybrid stats.
        var index = 0
        while index < groups.count {
            let group = groups[index]
            if group.isHeaderGroup {
                for segment in StatTemplates.shared.segment(group.lines) {
                    let text = segment.joined(separator: " ")
                    let mod = ParsedItem.Mod(text: text, tier: group.tier, values: extractValues(from: text))
                    appendMod(mod, category: group.category ?? .explicit, to: &item)
                }
                index += 1
            } else {
                // Consecutive simple-format lines from the same section are segmented together.
                let runCategory = group.category ?? .explicit
                var end = index
                var run: [RawModGroup] = []
                while end < groups.count,
                      !groups[end].isHeaderGroup,
                      (groups[end].category ?? .explicit) == runCategory {
                    run.append(groups[end])
                    end += 1
                }
                let runLines = run.flatMap(\.lines)
                var cursor = 0
                for segment in StatTemplates.shared.segment(runLines) {
                    let text = segment.joined(separator: " ")
                    let tier = cursor < run.count ? run[cursor].tier : nil
                    let mod = ParsedItem.Mod(text: text, tier: tier, values: extractValues(from: text))
                    appendMod(mod, category: runCategory, to: &item)
                    cursor += segment.count
                }
                index = end
            }
        }
    }

    private static func appendMod(_ mod: ParsedItem.Mod, category: ModCategory, to item: inout ParsedItem) {
        switch category {
        case .implicit: item.implicitMods.append(mod)
        case .explicit: item.explicitMods.append(mod)
        case .crafted: item.craftedMods.append(mod)
        case .enchant: item.enchantMods.append(mod)
        case .fractured: item.fracturedMods.append(mod)
        case .rune: item.runeMods.append(mod)
        case .corrupted: item.corruptedMods.append(mod)
        }
    }

    // MARK: - Mod helpers

    private static func isFlavorLine(_ text: String) -> Bool {
        let lower = text.lowercased()
        return lower.hasPrefix("can be used in a map device")
            || lower.contains("waystones can only be used once")
            || lower.hasPrefix("right click to use")
            || lower.hasPrefix("travel to ")
            || lower.hasPrefix("open a portal")
    }

    private static func trailingTag(_ line: String) -> String? {
        let tags = ["implicit", "rune", "enchant", "fractured", "crafted", "corrupted", "desecrated", "mutated"]
        return tags.first { line.hasSuffix("(\($0))") }
    }

    private static func category(forTag tag: String) -> ModCategory? {
        switch tag {
        case "implicit": return .implicit
        case "rune": return .rune
        case "enchant": return .enchant
        case "fractured": return .fractured
        case "crafted": return .crafted
        case "corrupted": return .corrupted
        default: return nil
        }
    }

    private static func category(fromAdvancedHeader line: String) -> ModCategory? {
        let lower = line.lowercased()
        if lower.contains("implicit") { return .implicit }
        if lower.contains("enchant") { return .enchant }
        if lower.contains("fractured") { return .fractured }
        if lower.contains("rune") { return .rune }
        if lower.contains("crafted") { return .crafted }
        if lower.contains("corrupted") { return .corrupted }
        if lower.contains("prefix modifier") || lower.contains("suffix modifier") { return .explicit }
        return nil
    }

    private static func sectionHeaderCategory(_ line: String) -> ModCategory? {
        switch line {
        case "Implicit:": return .implicit
        case "Explicit Modifiers:": return .explicit
        case "Crafted Modifiers:": return .crafted
        case "Enchantments:": return .enchant
        case "Fractured Modifiers:": return .fractured
        case "Rune Modifiers:": return .rune
        case "Corrupted Modifiers:": return .corrupted
        default: return nil
        }
    }

    private static func firstInt(in text: String, pattern: String) -> Int? {
        guard let regex = try? NSRegularExpression(pattern: pattern),
              let match = regex.firstMatch(in: text, range: NSRange(text.startIndex..., in: text)),
              match.numberOfRanges > 1,
              let range = Range(match.range(at: 1), in: text) else { return nil }
        return Int(text[range])
    }

    private static func extractValues(from text: String) -> [Double] {
        guard let regex = try? NSRegularExpression(pattern: #"-?\d+(?:\.\d+)?"#) else { return [] }
        let range = NSRange(text.startIndex..., in: text)
        return regex.matches(in: text, range: range).compactMap { match in
            guard let r = Range(match.range, in: text) else { return nil }
            return Double(text[r])
        }
    }

    private static func cleanValue(_ value: String) -> String {
        value
            .replacingOccurrences(of: " (augmented)", with: "")
            .replacingOccurrences(of: " (unmet)", with: "")
            .replacingOccurrences(of: " (local)", with: "")
            .trimmingCharacters(in: .whitespaces)
    }

    // MARK: - Derived values

    private static func calculateDerived(_ item: inout ParsedItem) {
        var physMin: Double = 0, physMax: Double = 0
        var elemMin: Double = 0, elemMax: Double = 0
        var chaosMin: Double = 0, chaosMax: Double = 0

        for prop in item.properties {
            let value = prop.values.first?.first ?? ""
            switch prop.name.lowercased() {
            case "physical damage":
                if let (min, max) = parseDamageRange(value) {
                    physMin = min; physMax = max
                }
            case "elemental damage":
                for part in prop.values {
                    if let (min, max) = parseDamageRange(part.first ?? "") {
                        elemMin += min; elemMax += max
                    }
                }
            case "fire damage":
                if let (min, max) = parseDamageRange(value) {
                    elemMin += min; elemMax += max
                }
            case "cold damage":
                if let (min, max) = parseDamageRange(value) {
                    elemMin += min; elemMax += max
                }
            case "lightning damage":
                if let (min, max) = parseDamageRange(value) {
                    elemMin += min; elemMax += max
                }
            case "chaos damage":
                if let (min, max) = parseDamageRange(value) {
                    chaosMin = min; chaosMax = max
                }
            case "attacks per second":
                item.attacksPerSecond = parseSingleValue(value)
            case "critical hit chance" where item.rarity != .waystone:
                item.critChance = parseSingleValue(value)
            case "armour":
                item.armour = Int(parseSingleValue(value))
            case "evasion rating", "evasion":
                item.evasion = Int(parseSingleValue(value))
            case "energy shield":
                item.energyShield = Int(parseSingleValue(value))
            case "runic ward", "ward":
                item.ward = Int(parseSingleValue(value))
            case "block chance", "chance to block":
                item.blockChance = Int(parseSingleValue(value))
            case "spirit":
                item.spirit = Int(parseSingleValue(value))
            default:
                break
            }
        }

        item.physicalDamageMin = Int(physMin)
        item.physicalDamageMax = Int(physMax)
        item.elementalDamageMin = Int(elemMin)
        item.elementalDamageMax = Int(elemMax)

        let aps = item.attacksPerSecond ?? 1.0

        if physMax > 0 {
            item.physicalDPS = (physMin + physMax) / 2.0 * aps
        }
        if elemMax > 0 {
            item.elementalDPS = (elemMin + elemMax) / 2.0 * aps
        }
        let totalMin = physMin + elemMin + chaosMin
        let totalMax = physMax + elemMax + chaosMax
        if totalMax > 0 && item.attacksPerSecond != nil {
            item.dps = (totalMin + totalMax) / 2.0 * aps
        }
    }

    private static func parseDamageRange(_ text: String) -> (Double, Double)? {
        let parts = text.components(separatedBy: "-")
        guard parts.count == 2,
              let min = Double(parts[0].trimmingCharacters(in: .whitespaces)),
              let max = Double(parts[1].trimmingCharacters(in: .whitespaces)) else { return nil }
        return (min, max)
    }

    private static func parseSingleValue(_ text: String) -> Double {
        let cleaned = text
            .replacingOccurrences(of: "%", with: "")
            .trimmingCharacters(in: .whitespaces)
        return Double(cleaned) ?? 0
    }
}
