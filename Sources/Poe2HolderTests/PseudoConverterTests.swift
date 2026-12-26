import XCTest
@testable import Poe2Holder

final class PseudoConverterTests: XCTestCase {
    private func makeMatch(_ text: String, type: ModType = .explicit, confidence: Double = 1.0) -> ModMatch {
        ModMatch(
            mod: ParsedItem.Mod(text: text, tier: nil, values: numbers(in: text)),
            result: MatchResult(statID: "explicit.test", confidence: confidence, text: text),
            type: type
        )
    }

    private func numbers(in text: String) -> [Double] {
        let regex = try! NSRegularExpression(pattern: #"-?\d+(?:\.\d+)?"#)
        let ns = text as NSString
        return regex.matches(in: text, range: NSRange(location: 0, length: ns.length))
            .compactMap { Double(ns.substring(with: $0.range)) }
    }

    func testLifeAggregation() {
        let matched = [makeMatch("+45 to maximum Life"), makeMatch("+30 to maximum Life")]

        let conversion = PseudoConverter.convert(matched: matched)

        XCTAssertEqual(conversion.pseudoIDs, ["pseudo.pseudo_total_life"])
        XCTAssertEqual(conversion.consumedIndices, [0, 1])
        let filter = conversion.pseudoFilters.first
        XCTAssertEqual(filter?.id, "pseudo.pseudo_total_life")
        XCTAssertEqual(filter?.value?.min, 67)
        XCTAssertEqual(filter?.value?.max, 90)
        XCTAssertEqual(filter?.disabled, false)
    }

    func testResistances() {
        let matched = [
            makeMatch("+40% to Fire Resistance"),
            makeMatch("+35% to Cold Resistance"),
            makeMatch("+20% to all Elemental Resistances"),
        ]

        let conversion = PseudoConverter.convert(matched: matched)
        let byID = Dictionary(uniqueKeysWithValues: conversion.pseudoFilters.map { ($0.id, $0) })

        XCTAssertEqual(byID["pseudo.pseudo_total_fire_resistance"]?.value?.min, 54)
        XCTAssertEqual(byID["pseudo.pseudo_total_fire_resistance"]?.value?.max, 72)
        XCTAssertEqual(byID["pseudo.pseudo_total_cold_resistance"]?.value?.min, 49)
        XCTAssertEqual(byID["pseudo.pseudo_total_cold_resistance"]?.value?.max, 66)
        XCTAssertEqual(byID["pseudo.pseudo_total_lightning_resistance"]?.value?.min, 18)
        XCTAssertEqual(byID["pseudo.pseudo_total_lightning_resistance"]?.value?.max, 24)
        XCTAssertEqual(byID["pseudo.pseudo_total_elemental_resistance"]?.value?.min, 121)
        XCTAssertEqual(byID["pseudo.pseudo_total_elemental_resistance"]?.value?.max, 162)

        XCTAssertTrue(conversion.pseudoIDs.contains("pseudo.pseudo_total_fire_resistance"))
        XCTAssertTrue(conversion.pseudoIDs.contains("pseudo.pseudo_total_cold_resistance"))
        XCTAssertTrue(conversion.pseudoIDs.contains("pseudo.pseudo_total_lightning_resistance"))
        XCTAssertTrue(conversion.pseudoIDs.contains("pseudo.pseudo_total_elemental_resistance"))
        XCTAssertEqual(conversion.consumedIndices, [0, 1, 2])
    }

    func testUnavailablePseudoIDs() {
        let matched = [makeMatch("+45 to maximum Life")]

        let conversion = PseudoConverter.convert(matched: matched, availableStatIDs: [])

        XCTAssertTrue(conversion.pseudoFilters.isEmpty)
        XCTAssertTrue(conversion.consumedIndices.isEmpty)
        XCTAssertTrue(conversion.pseudoIDs.isEmpty)
    }

    func testNonPseudoModNotConsumed() {
        let matched = [makeMatch("Adds 6 to 14 Physical Damage to Attacks")]

        let conversion = PseudoConverter.convert(matched: matched)

        XCTAssertTrue(conversion.pseudoFilters.isEmpty)
        XCTAssertTrue(conversion.consumedIndices.isEmpty)
    }

    func testConditionalTextNotConverted() {
        let matched = [makeMatch("+10 to maximum Life per Charm")]

        let conversion = PseudoConverter.convert(matched: matched)

        XCTAssertTrue(conversion.pseudoFilters.isEmpty)
        XCTAssertTrue(conversion.consumedIndices.isEmpty)
    }
}
