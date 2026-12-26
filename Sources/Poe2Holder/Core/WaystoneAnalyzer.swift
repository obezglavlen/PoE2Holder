import Foundation

// MARK: - Models

struct WaystoneAnalysis {
    let tier: Int?
    let areaLevel: Int?
    let quantity: Int?
    let rarity: Int?
    let packSize: Int?
    let monsterEffectiveness: Int?
    let monsterRarity: Int?
    let revives: Int?
    let dropChance: Int?
    let mods: [WaystoneModFlag]
    let corrupted: Bool
    let riskLevel: RiskLevel
    let juiceLevel: JuiceLevel
    let warnings: [String]
    let regexSearch: String

    enum RiskLevel: String, CaseIterable {
        case safe = "Safe"
        case caution = "Caution"
        case dangerous = "Dangerous"
        case lethal = "Lethal"

        var color: String {
            switch self {
            case .safe: "7FFF7F"
            case .caution: "FFFF44"
            case .dangerous: "FF8844"
            case .lethal: "FF4444"
            }
        }
    }

    enum JuiceLevel: String, CaseIterable {
        case none = "None"
        case low = "Low"
        case medium = "Medium"
        case high = "High"
        case godly = "Godly"

        var color: String {
            switch self {
            case .none: "5A554C"
            case .low: "C8A96E"
            case .medium: "D4AF37"
            case .high: "FF8844"
            case .godly: "FF4444"
            }
        }
    }

    struct WaystoneModFlag: Equatable, Hashable {
        let text: String
        let severity: Severity
        let explanation: String

        enum Severity: String, CaseIterable {
            case info, warning, dangerous, lethal
        }
    }
}

// MARK: - Analyzer

enum WaystoneAnalyzer {

    // MARK: - Known bad mods with descriptions

    private struct ModRule {
        let pattern: String // case-insensitive substring match
        let severity: WaystoneAnalysis.WaystoneModFlag.Severity
        let explanation: String
    }

    private static let rules: [ModRule] = [
        // Reflect
        ModRule(pattern: "reflects", severity: .lethal, explanation: "Reflects physical or elemental damage back at you"),
        ModRule(pattern: "reflect", severity: .lethal, explanation: "Reflects damage back at you"),

        // No regen
        ModRule(pattern: "cannot regenerate", severity: .dangerous, explanation: "No life or mana regeneration"),
        ModRule(pattern: "no regeneration", severity: .dangerous, explanation: "No life or mana regeneration"),

        // Reduced regen
        ModRule(pattern: "reduced life recovery", severity: .warning, explanation: "Life recovery rate reduced"),
        ModRule(pattern: "reduced mana recovery", severity: .warning, explanation: "Mana recovery rate reduced"),
        ModRule(pattern: "reduced recovery", severity: .warning, explanation: "Recovery rate reduced"),

        // Curses
        ModRule(pattern: "temporal chains", severity: .warning, explanation: "You are slowed by Temporal Chains"),
        ModRule(pattern: "enfeeble", severity: .warning, explanation: "You deal less damage and are less accurate"),
        ModRule(pattern: "elemental weakness", severity: .warning, explanation: "Your elemental resistances are lowered"),
        ModRule(pattern: "vulnerability", severity: .warning, explanation: "You take increased physical damage"),

        // Ailment avoidance
        ModRule(pattern: "avoid elemental ailments", severity: .dangerous, explanation: "Monsters avoid elemental ailments (chill, freeze, shock, ignite)"),
        ModRule(pattern: "avoid poison", severity: .warning, explanation: "Monsters avoid poison"),
        ModRule(pattern: "avoid bleeding", severity: .warning, explanation: "Monsters avoid bleeding"),

        // Resistances
        ModRule(pattern: "elemental resistances", severity: .warning, explanation: "Monsters have increased elemental resistance"),
        ModRule(pattern: "elemental resistance", severity: .warning, explanation: "Monsters have increased elemental resistance"),
        ModRule(pattern: "chaos resistance", severity: .warning, explanation: "Monsters have increased chaos resistance"),
        ModRule(pattern: "physical resistance", severity: .dangerous, explanation: "Monsters have increased physical resistance"),

        // Extra damage (current 1.0 wording: "Monsters deal X% of Damage as Extra Fire")
        ModRule(pattern: "as extra fire", severity: .warning, explanation: "Monsters deal extra fire damage"),
        ModRule(pattern: "as extra cold", severity: .warning, explanation: "Monsters deal extra cold damage"),
        ModRule(pattern: "as extra lightning", severity: .warning, explanation: "Monsters deal extra lightning damage"),
        ModRule(pattern: "as extra chaos", severity: .dangerous, explanation: "Monsters deal extra chaos damage"),
        ModRule(pattern: "extra fire damage", severity: .warning, explanation: "Monsters deal extra fire damage"),
        ModRule(pattern: "extra cold damage", severity: .warning, explanation: "Monsters deal extra cold damage"),
        ModRule(pattern: "extra lightning damage", severity: .warning, explanation: "Monsters deal extra lightning damage"),
        ModRule(pattern: "extra chaos damage", severity: .dangerous, explanation: "Monsters deal extra chaos damage"),
        ModRule(pattern: "extra physical damage", severity: .warning, explanation: "Monsters deal extra physical damage"),
        ModRule(pattern: "monsters deal", severity: .warning, explanation: "Monsters deal extra damage"),

        // Elemental ailments
        ModRule(pattern: "elemental ailment application", severity: .dangerous, explanation: "Monsters apply elemental ailments much more often"),

        // Ground effects
        ModRule(pattern: "ignited ground", severity: .dangerous, explanation: "Area has patches of Ignited Ground"),
        ModRule(pattern: "shocked ground", severity: .dangerous, explanation: "Area has patches of Shocked Ground"),
        ModRule(pattern: "chilled ground", severity: .warning, explanation: "Area has patches of Chilled Ground"),
        ModRule(pattern: "burning ground", severity: .warning, explanation: "Area has patches of Burning Ground"),

        // Cooldown recovery
        ModRule(pattern: "cooldown recovery rate", severity: .warning, explanation: "Players have less Cooldown Recovery Rate"),

        // Crit
        ModRule(pattern: "critical strike", severity: .dangerous, explanation: "Monsters have increased critical strike chance/multiplier"),
        ModRule(pattern: "powerful crit", severity: .dangerous, explanation: "Monsters have increased critical strike chance"),

        // Speed
        ModRule(pattern: "attack speed", severity: .warning, explanation: "Monsters attack faster"),
        ModRule(pattern: "cast speed", severity: .warning, explanation: "Monsters cast faster"),
        ModRule(pattern: "movement speed", severity: .warning, explanation: "Monsters move faster"),

        // Life/ES
        ModRule(pattern: "monster life", severity: .info, explanation: "Monsters have more life"),
        ModRule(pattern: "more life", severity: .info, explanation: "Monsters have more life"),
        ModRule(pattern: "energy shield", severity: .info, explanation: "Monsters have extra energy shield"),

        // Less effect of curses
        ModRule(pattern: "less effect of curses", severity: .info, explanation: "Curses are less effective on monsters"),

        // Stun
        ModRule(pattern: "cannot be stunned", severity: .warning, explanation: "Monsters cannot be stunned"),
        ModRule(pattern: "stun buildup", severity: .warning, explanation: "Monsters build stun faster"),
        ModRule(pattern: "stun threshold", severity: .info, explanation: "Monsters have increased stun threshold"),

        // Less damage
        ModRule(pattern: "less damage", severity: .warning, explanation: "You deal less damage"),
        ModRule(pattern: "reduced damage", severity: .warning, explanation: "You deal reduced damage"),

        // Area/AoE
        ModRule(pattern: "increased area", severity: .info, explanation: "Monsters have increased area of effect"),

        // Accuracy
        ModRule(pattern: "accurate", severity: .warning, explanation: "Monsters are more accurate"),

        // Ailments on hit
        ModRule(pattern: "always ignite", severity: .dangerous, explanation: "Monsters always ignite on hit"),
        ModRule(pattern: "always shock", severity: .dangerous, explanation: "Monsters always shock on hit"),
        ModRule(pattern: "always freeze", severity: .dangerous, explanation: "Monsters always freeze on hit"),
        ModRule(pattern: "always poison", severity: .dangerous, explanation: "Monsters always poison on hit"),
        ModRule(pattern: "always bleed", severity: .dangerous, explanation: "Monsters always inflict bleeding"),

        // Less block/evasion/armour
        ModRule(pattern: "cannot block", severity: .dangerous, explanation: "You cannot block"),
        ModRule(pattern: "less armour", severity: .warning, explanation: "You have less armour"),
        ModRule(pattern: "less evasion", severity: .warning, explanation: "You have less evasion"),

        // Leech
        ModRule(pattern: "cannot leech", severity: .dangerous, explanation: "You cannot leech life or mana"),
    ]

    // MARK: - Public API

    /// Analyze a waystone from clipboard text. Returns nil if not a waystone.
    static func analyze(_ rawText: String) -> WaystoneAnalysis? {
        guard let item = ItemParser.parse(rawText) else { return nil }

        // Waystones can come as "Waystone (Tier N)" or "Rarity: Waystone"
        var isWaystone = item.rarity == .waystone
        if !isWaystone, item.name.lowercased().contains("waystone") {
            isWaystone = true
        }
        guard isWaystone else { return nil }

        return analyzeItem(item)
    }

    /// Analyze a parsed waystone item.
    static func analyzeItem(_ item: ParsedItem) -> WaystoneAnalysis {
        let allMods = item.implicitMods + item.explicitMods + item.corruptedMods

        // Mod-derived fallback for older formats where stats appear as mods
        var modQuantity: Int?
        var modRarity: Int?
        var modPackSize: Int?
        var modMonsterEffectiveness: Int?
        var modMonsterRarity: Int?
        var modRevives: Int?
        var modDropChance: Int?

        for mod in allMods {
            let text = mod.text.lowercased()
            let nums = mod.values
            if text.contains("rarity of items") || text.contains("increased rarity") {
                modRarity = nums.first.map { Int($0) }
            } else if text.contains("quantity of items") || text.contains("increased quantity") {
                modQuantity = nums.first.map { Int($0) }
            } else if text.contains("pack size") {
                modPackSize = nums.first.map { Int($0) }
            } else if text.contains("magic monsters") || text.contains("monster effectiveness") {
                modMonsterEffectiveness = nums.first.map { Int($0) }
            } else if text.contains("rare monsters") || text.contains("monster rarity") {
                modMonsterRarity = nums.first.map { Int($0) }
            } else if text.contains("revives") {
                modRevives = nums.first.map { Int($0) }
            } else if text.contains("drop chance") || text.contains("waystone drop chance") {
                modDropChance = nums.first.map { Int($0) }
            }
        }

        // Also check implicit mods
        for mod in item.implicitMods {
            let text = mod.text.lowercased()
            if text.contains("quantity") { modQuantity = mod.values.first.map { Int($0) } }
            else if text.contains("rarity") { modRarity = mod.values.first.map { Int($0) } }
            else if text.contains("pack size") { modPackSize = mod.values.first.map { Int($0) } }
        }

        // Typed item fields take priority, then mod-derived fallback
        let areaLevel = item.waystoneMonsterLevel ?? item.waystoneAreaLevel ?? item.itemLevel
        let quantity = item.waystoneQuantity ?? modQuantity
        let rarity = item.waystoneRarity ?? modRarity
        let packSize = item.waystonePackSize ?? modPackSize
        let monsterEffectiveness = item.waystoneMonsterEffectiveness ?? modMonsterEffectiveness
        let monsterRarity = item.waystoneMonsterRarity ?? modMonsterRarity
        let revives = item.waystoneRevives ?? modRevives
        let dropChance = item.waystoneDropChance ?? modDropChance

        // Flag every mod; unmatched mods are neutral info
        var flags: [WaystoneAnalysis.WaystoneModFlag] = []
        for mod in allMods {
            let lower = mod.text.lowercased()
            if let rule = rules.first(where: { lower.contains($0.pattern.lowercased()) }) {
                flags.append(WaystoneAnalysis.WaystoneModFlag(
                    text: mod.text,
                    severity: rule.severity,
                    explanation: rule.explanation
                ))
            } else {
                flags.append(WaystoneAnalysis.WaystoneModFlag(
                    text: mod.text,
                    severity: .info,
                    explanation: "No special danger flagged"
                ))
            }
        }

        // Determine risk level (info flags are neutral and do not count)
        let riskLevel: WaystoneAnalysis.RiskLevel = {
            if flags.contains(where: { $0.severity == .lethal }) { return .lethal }
            let dangerous = flags.filter { $0.severity == .dangerous }.count
            let warnings = flags.filter { $0.severity == .warning }.count
            if dangerous >= 2 { return .dangerous }
            if dangerous == 1 { return .dangerous }
            if warnings >= 3 { return .dangerous }
            if warnings >= 1 { return .caution }
            return .safe
        }()

        // Determine juice level
        let juiceLevel: WaystoneAnalysis.JuiceLevel = {
            let qty = quantity ?? 0
            let rar = rarity ?? 0
            let pack = packSize ?? 0
            let score = Double(qty) * 1.0 + Double(rar) * 0.8 + Double(pack) * 1.5

            if score >= 200 { return .godly }
            if score >= 120 { return .high }
            if score >= 60 { return .medium }
            if score > 0 { return .low }
            return .none
        }()

        // Build warnings text
        var warnings: [String] = []
        for flag in flags {
            switch flag.severity {
            case .lethal: warnings.append("☠ \(flag.text) — \(flag.explanation)")
            case .dangerous: warnings.append("⚠ \(flag.text) — \(flag.explanation)")
            case .warning: warnings.append("⚡ \(flag.text) — \(flag.explanation)")
            case .info: break
            }
        }

        // Build regex search string for stash
        let regexParts = allMods.map { mod -> String in
            let clean = NSRegularExpression.escapedPattern(for: mod.text)
                .replacingOccurrences(of: "\\+", with: "\\\\+")
            return "\"\(clean)\""
        }
        let regexSearch = regexParts.isEmpty ? "" : regexParts.joined(separator: " ")

        return WaystoneAnalysis(
            tier: item.waystoneTier,
            areaLevel: areaLevel,
            quantity: quantity,
            rarity: rarity,
            packSize: packSize,
            monsterEffectiveness: monsterEffectiveness,
            monsterRarity: monsterRarity,
            revives: revives,
            dropChance: dropChance,
            mods: flags,
            corrupted: item.corrupted,
            riskLevel: riskLevel,
            juiceLevel: juiceLevel,
            warnings: warnings,
            regexSearch: regexSearch
        )
    }
}
