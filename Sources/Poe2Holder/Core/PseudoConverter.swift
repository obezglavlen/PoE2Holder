import Foundation

struct PseudoConversion {
    let pseudoFilters: [TradeQuery.StatCondition]
    let consumedIndices: Set<Int>   // indices into the `matched` array passed in
    let pseudoIDs: [String]
}

/// Collapses plain life/mana/ES/attribute/resistance mods into trade pseudo stat totals.
enum PseudoConverter {
    private enum BaseStat: Hashable {
        case life, mana, energyShield, strength, dexterity, intelligence
        case fire, cold, lightning, chaos
    }

    private static let convertibleTypes: Set<ModType> = [.explicit, .fractured, .crafted]

    private static let resistanceRegex = try! NSRegularExpression(
        pattern: #"^[+-]?(\d+(?:\.\d+)?)% to (Fire|Cold|Lightning|Chaos) Resistance$"#,
        options: [.caseInsensitive]
    )

    private static let simpleRules: [(regex: NSRegularExpression, stats: [BaseStat])] = [
        (try! NSRegularExpression(pattern: #"^[+-]?(\d+(?:\.\d+)?) to maximum Life$"#, options: [.caseInsensitive]), [.life]),
        (try! NSRegularExpression(pattern: #"^[+-]?(\d+(?:\.\d+)?) to maximum Mana$"#, options: [.caseInsensitive]), [.mana]),
        (try! NSRegularExpression(pattern: #"^[+-]?(\d+(?:\.\d+)?) to maximum Energy Shield$"#, options: [.caseInsensitive]), [.energyShield]),
        (try! NSRegularExpression(pattern: #"^[+-]?(\d+(?:\.\d+)?) to Strength$"#, options: [.caseInsensitive]), [.strength]),
        (try! NSRegularExpression(pattern: #"^[+-]?(\d+(?:\.\d+)?) to Dexterity$"#, options: [.caseInsensitive]), [.dexterity]),
        (try! NSRegularExpression(pattern: #"^[+-]?(\d+(?:\.\d+)?) to Intelligence$"#, options: [.caseInsensitive]), [.intelligence]),
        (try! NSRegularExpression(pattern: #"^[+-]?(\d+(?:\.\d+)?) to all Attributes$"#, options: [.caseInsensitive]), [.strength, .dexterity, .intelligence]),
        (try! NSRegularExpression(pattern: #"^[+-]?(\d+(?:\.\d+)?)% to all Elemental Resistances$"#, options: [.caseInsensitive]), [.fire, .cold, .lightning]),
        (try! NSRegularExpression(pattern: #"^[+-]?(\d+(?:\.\d+)?)% to all Resistances$"#, options: [.caseInsensitive]), [.fire, .cold, .lightning, .chaos]),
    ]

    static func convert(matched: [ModMatch], availableStatIDs: Set<String>? = nil) -> PseudoConversion {
        var totals: [BaseStat: Double] = [:]
        var contributors: [BaseStat: Set<Int>] = [:]

        for (index, match) in matched.enumerated() {
            guard match.result.confidence >= 0.5,
                  convertibleTypes.contains(match.type),
                  let parsed = parse(match.mod) else { continue }
            for stat in parsed.stats {
                totals[stat, default: 0] += parsed.value
                contributors[stat, default: []].insert(index)
            }
        }

        var pseudoFilters: [TradeQuery.StatCondition] = []
        var consumedIndices: Set<Int> = []
        var pseudoIDs: [String] = []

        func emit(_ id: String, total: Double, indices: Set<Int>) {
            guard total > 0 else { return }
            if let availableStatIDs, !availableStatIDs.contains(id) { return }
            pseudoFilters.append(TradeQuery.StatCondition(
                id: id,
                value: TradeQuery.ValueRange(min: floor(total * 0.9), max: ceil(total * 1.2)),
                disabled: false
            ))
            pseudoIDs.append(id)
            consumedIndices.formUnion(indices)
        }

        func total(_ stat: BaseStat) -> Double { totals[stat] ?? 0 }
        func indices(_ stat: BaseStat) -> Set<Int> { contributors[stat] ?? [] }

        emit("pseudo.pseudo_total_life", total: total(.life), indices: indices(.life))
        emit("pseudo.pseudo_total_mana", total: total(.mana), indices: indices(.mana))
        emit("pseudo.pseudo_total_energy_shield", total: total(.energyShield), indices: indices(.energyShield))
        emit("pseudo.pseudo_total_strength", total: total(.strength), indices: indices(.strength))
        emit("pseudo.pseudo_total_dexterity", total: total(.dexterity), indices: indices(.dexterity))
        emit("pseudo.pseudo_total_intelligence", total: total(.intelligence), indices: indices(.intelligence))

        let fire = total(.fire)
        let cold = total(.cold)
        let lightning = total(.lightning)
        let chaos = total(.chaos)

        emit("pseudo.pseudo_total_fire_resistance", total: fire, indices: indices(.fire))
        emit("pseudo.pseudo_total_cold_resistance", total: cold, indices: indices(.cold))
        emit("pseudo.pseudo_total_lightning_resistance", total: lightning, indices: indices(.lightning))
        emit("pseudo.pseudo_total_chaos_resistance", total: chaos, indices: indices(.chaos))

        let elementalIndices = indices(.fire).union(indices(.cold)).union(indices(.lightning))
        emit("pseudo.pseudo_total_elemental_resistance", total: fire + cold + lightning, indices: elementalIndices)

        let allResistanceIndices = elementalIndices.union(indices(.chaos))
        emit("pseudo.pseudo_total_resistance", total: fire + cold + lightning + chaos, indices: allResistanceIndices)

        return PseudoConversion(
            pseudoFilters: pseudoFilters,
            consumedIndices: consumedIndices,
            pseudoIDs: pseudoIDs
        )
    }

    // MARK: - Private

    private static func parse(_ mod: ParsedItem.Mod) -> (stats: [BaseStat], value: Double)? {
        let text = mod.text.trimmingCharacters(in: .whitespacesAndNewlines)
        let range = NSRange(text.startIndex..<text.endIndex, in: text)

        func signedValue(_ magnitude: Double) -> Double {
            text.hasPrefix("-") ? -magnitude : magnitude
        }

        if let match = resistanceRegex.firstMatch(in: text, options: [], range: range),
           let elementRange = Range(match.range(at: 2), in: text) {
            let stat: BaseStat
            switch text[elementRange].lowercased() {
            case "fire": stat = .fire
            case "cold": stat = .cold
            case "lightning": stat = .lightning
            case "chaos": stat = .chaos
            default: return nil
            }
            let captured = Range(match.range(at: 1), in: text).flatMap { Double(text[$0]) }
            return ([stat], signedValue(captured ?? mod.values.first ?? 0))
        }

        for rule in simpleRules {
            guard let match = rule.regex.firstMatch(in: text, options: [], range: range) else { continue }
            let captured = Range(match.range(at: 1), in: text).flatMap { Double(text[$0]) }
            return (rule.stats, signedValue(captured ?? mod.values.first ?? 0))
        }

        return nil
    }
}
