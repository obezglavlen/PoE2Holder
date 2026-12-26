import XCTest
@testable import Poe2Holder

final class ModMatcherTests: XCTestCase {
    private let stats = [
        StatEntry(id: "stat.life", text: "+# to maximum Life", type: "explicit"),
        StatEntry(id: "stat.fire_res", text: "+#% to Fire Resistance", type: "explicit"),
        StatEntry(id: "stat.cold_res", text: "+#% to Cold Resistance", type: "explicit"),
    ]

    private func makeItem() -> ParsedItem {
        let text = """
        Rarity: Rare
        Doom Loop
        Gold Ring
        --------
        Item Level: 80
        --------
        Explicit Modifiers:
        +45 to maximum Life
        +32% to Fire Resistance
        +28% to Cold Resistance
        """
        return ItemParser.parse(text)!
    }

    func testMatchAllMatchesEveryMod() async {
        let matcher = ModMatcher()
        await matcher.loadStats(stats)

        let (matched, unmatched) = await matcher.matchAll(from: makeItem())

        XCTAssertEqual(matched.map(\.result.statID), ["stat.life", "stat.fire_res", "stat.cold_res"])
        XCTAssertTrue(unmatched.isEmpty)
    }

    func testMatchAllHonoursSelectedIndices() async {
        let matcher = ModMatcher()
        await matcher.loadStats(stats)

        let (matched, unmatched) = await matcher.matchAll(from: makeItem(), selectedIndices: [0, 2])

        XCTAssertEqual(matched.map(\.result.statID), ["stat.life", "stat.cold_res"])
        XCTAssertTrue(unmatched.isEmpty)
    }

    func testMatchAllBeforeLoadReturnsEverythingUnmatched() async {
        let matcher = ModMatcher()
        let item = makeItem()

        let (matched, unmatched) = await matcher.matchAll(from: item)

        XCTAssertTrue(matched.isEmpty)
        XCTAssertEqual(unmatched.count, item.allMods.count)
    }

    func testTypedModsMatchesAllModsOrder() {
        let item = makeItem()
        XCTAssertEqual(item.typedMods.map { $0.mod }, item.allMods)
        XCTAssertEqual(item.typedMods.map { $0.type }, [.explicit, .explicit, .explicit])
    }

    // The conditional "per socketed gem" stat is listed first and is longer; the plain stat must win.
    private let coldResStats = [
        StatEntry(id: "stat.cold_res_per_gem", text: "+#% to maximum Cold Resistance per blue Socketed Gem", type: "explicit"),
        StatEntry(id: "stat.cold_res", text: "+#% to Cold Resistance", type: "explicit"),
    ]

    func testColdResistancePrefersPlainStatOverPerSocketedGem() async {
        let matcher = ModMatcher()
        await matcher.loadStats(coldResStats)

        let mod = ParsedItem.Mod(text: "+24% to Cold Resistance", tier: nil, values: [24])
        let result = await matcher.match(mod, type: .explicit)

        XCTAssertEqual(result?.statID, "stat.cold_res")
    }

    func testColdResistanceFuzzyScoreRejectsPerSocketedGem() async {
        let matcher = ModMatcher()
        await matcher.loadStats(coldResStats)

        // No leading "+", so the numeric-template shortcut does not apply and fuzzy scoring decides.
        let mod = ParsedItem.Mod(text: "24% to Cold Resistance", tier: nil, values: [24])
        let result = await matcher.match(mod, type: .explicit)

        XCTAssertEqual(result?.statID, "stat.cold_res")
        XCTAssertNotEqual(result?.statID, "stat.cold_res_per_gem")
    }
}
