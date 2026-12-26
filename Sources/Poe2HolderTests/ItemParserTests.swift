import XCTest
@testable import Poe2Holder

final class ItemParserTests: XCTestCase {

    func testParseRareBodyArmour() {
        let text = """
        Rarity: Rare
        Viper Ward
        Expert Hexer's Robe
        --------
        Item Level: 78
        Quality: 20
        --------
        Armour: 487
        Energy Shield: 234
        --------
        Requirements:
        Level: 70
        Int: 157
        --------
        Implicit:
        Grants 1 Runic Ward per 8 Energy Shield on Equipped Helmet
        --------
        Explicit Modifiers:
        68% increased Armour and Energy Shield
        +45 to maximum Life
        +72 to maximum Mana
        +28% to Cold Resistance
        24% increased Rarity of Items found
        Regenerate 12.6 Life per second
        """

        let item = ItemParser.parse(text)
        XCTAssertNotNil(item)
        XCTAssertEqual(item?.rarity, .rare)
        XCTAssertEqual(item?.name, "Viper Ward")
        XCTAssertEqual(item?.baseType, "Expert Hexer's Robe")
        XCTAssertEqual(item?.itemLevel, 78)
        XCTAssertEqual(item?.quality, 20)
        XCTAssertEqual(item?.armour, 487)
        XCTAssertEqual(item?.energyShield, 234)
        XCTAssertEqual(item?.explicitMods.count, 6)
        XCTAssertEqual(item?.implicitMods.count, 1)
        XCTAssertEqual(item?.requirements.count, 2)
    }

    func testParseUniqueItem() {
        let text = """
        Rarity: Unique
        Goldrim
        Leather Cap
        --------
        Item Level: 42
        --------
        Evasion Rating: 96
        --------
        Requirements:
        Level: 12
        --------
        Explicit Modifiers:
        +32% to all Elemental Resistances
        Reflects 4 Physical Damage to Melee Attackers
        +27 to Evasion Rating
        10% increased Rarity of Items found
        """

        let item = ItemParser.parse(text)
        XCTAssertNotNil(item)
        XCTAssertEqual(item?.rarity, .unique)
        XCTAssertEqual(item?.name, "Goldrim")
        XCTAssertEqual(item?.baseType, "Leather Cap")
        XCTAssertEqual(item?.evasion, 96)
        XCTAssertEqual(item?.explicitMods.count, 4)
    }

    func testParseWeapon() {
        let text = """
        Rarity: Rare
        Rage Hew
        Advanced Barrier Quarterstaff
        --------
        Item Level: 72
        Quality: 16
        --------
        Physical Damage: 33-77
        Elemental Damage: 0-0
        Attacks per Second: 1.71
        --------
        Requirements:
        Level: 65
        Dex: 96
        Int: 46
        --------
        Explicit Modifiers:
        Adds 14 to 33 Physical Damage
        47% increased Physical Damage
        +35 to Dexterity
        24% increased Critical Hit Chance
        +13% to Lightning Resistance
        """

        let item = ItemParser.parse(text)
        XCTAssertNotNil(item)
        XCTAssertEqual(item?.rarity, .rare)
        XCTAssertNotNil(item?.dps)
        XCTAssertNotNil(item?.physicalDPS)
        XCTAssertNotNil(item?.attacksPerSecond)
        XCTAssertEqual(item?.explicitMods.count, 5)
    }

    func testParseWaystone() {
        let text = """
        Waystone (Tier 11)
        --------
        Area Level: 75
        --------
        Explicit Modifiers:
        26% increased Quantity of Items found in this Area
        52% increased Rarity of Items found in this Area
        20% increased Pack Size
        Monsters reflect 13% of Physical Damage
        Monsters deal 71% extra Physical Damage as Cold
        Monsters have 40% increased Critical Strike Chance
        """

        let item = ItemParser.parse(text)
        XCTAssertNotNil(item)
        XCTAssertEqual(item?.rarity, .waystone)
        XCTAssertEqual(item?.waystoneTier, 11)
        XCTAssertEqual(item?.waystoneAreaLevel, 75)
        XCTAssertEqual(item?.explicitMods.count, 6)
    }

    func testParseWithAdvancedTiers() {
        let text = """
        Rarity: Rare
        Doom Loop
        Expert Ring
        --------
        Item Level: 82
        --------
        Explicit Modifiers:
        Adds 6 to 14 Physical Damage to Attacks (Tier: 4)
        +47 to maximum Life (Tier: 2)
        +32% to Fire Resistance (Tier: 5)
        """

        let item = ItemParser.parse(text)
        XCTAssertNotNil(item)
        XCTAssertEqual(item?.explicitMods.count, 3)
        let lifeMod = item?.explicitMods.first(where: { $0.text.contains("maximum Life") })
        XCTAssertEqual(lifeMod?.tier, 2)
    }

    func testParseCurrency() {
        let text = """
        Rarity: Currency
        Chaos Orb
        --------
        Stack Size: 20/20
        """

        let item = ItemParser.parse(text)
        XCTAssertNotNil(item)
        XCTAssertEqual(item?.rarity, .currency)
        XCTAssertEqual(item?.name, "Chaos Orb")
    }

    func testParseItemClass() {
        let text = """
        Item Class: Body Armours
        Rarity: Rare
        Viper Ward
        Expert Hexer's Robe
        --------
        Item Level: 78
        """
        let item = ItemParser.parse(text)
        XCTAssertEqual(item?.itemClass, "Body Armours")
        XCTAssertEqual(item?.name, "Viper Ward")
        XCTAssertEqual(item?.baseType, "Expert Hexer's Robe")
    }

    func testParseEmptyText() {
        XCTAssertNil(ItemParser.parse(""))
        XCTAssertNil(ItemParser.parse("not an item"))
    }

    func testParseWaystoneV1RealFormat() {
        let text = """
        Item Class: Waystones
        Rarity: Rare
        Abandoned Bearings
        Waystone (Tier 15)
        --------
        Monster Level: 79
        Revives Available: 0 (augmented)
        Item Rarity: +37% (augmented)
        Pack Size: +9% (augmented)
        Monster Rarity: +23% (augmented)
        Monster Effectiveness: +44% (augmented)
        Waystone Drop Chance: +125% (augmented)
        --------
        Item Level: 80
        --------
        { Prefix Modifier "Tough" (Tier: 1) }
        25(20-25)% more Monster Life
        { Prefix Modifier "Impacting" (Tier: 1) }
        Monsters have 98(90-100)% increased Stun Buildup
        { Prefix Modifier "Fleeting" (Tier: 1) }
        Monsters have 10(10-15)% increased Attack, Cast and Movement Speed
        { Prefix Modifier "Infernal" (Tier: 1) }
        Monsters deal 17(15-19)% of Damage as Extra Fire
        { Suffix Modifier "of Overpowering" (Tier: 1) }
        Monster have 111(100-119)% increased Elemental Ailment Application
        { Suffix Modifier "of the Prism" (Tier: 1) }
        +32(30-34)% Monster Elemental Resistances
        { Suffix Modifier "of Flames" (Tier: 1) }
        Area has patches of Ignited Ground
        { Suffix Modifier "of Fatigue" (Tier: 1) }
        Players have 25(30-25)% less Cooldown Recovery Rate
        --------
        Can be used in a Map Device, allowing you to enter a Map. Waystones can only be used once.
        --------
        Corrupted
        """

        let item = ItemParser.parse(text)
        XCTAssertNotNil(item)
        XCTAssertEqual(item?.rarity, .waystone)
        XCTAssertEqual(item?.name, "Abandoned Bearings")
        XCTAssertEqual(item?.baseType, "Waystone (Tier 15)")
        XCTAssertEqual(item?.waystoneTier, 15)
        XCTAssertEqual(item?.waystoneMonsterLevel, 79)
        XCTAssertEqual(item?.waystoneRevives, 0)
        XCTAssertEqual(item?.waystoneRarity, 37)
        XCTAssertEqual(item?.waystonePackSize, 9)
        XCTAssertEqual(item?.waystoneMonsterRarity, 23)
        XCTAssertEqual(item?.waystoneMonsterEffectiveness, 44)
        XCTAssertEqual(item?.waystoneDropChance, 125)
        XCTAssertEqual(item?.itemLevel, 80)
        XCTAssertEqual(item?.corrupted, true)
        XCTAssertEqual(item?.explicitMods.count, 8)
        XCTAssertFalse(item?.explicitMods.contains(where: {
            $0.text.contains("Can be used in a Map Device") || $0.text.contains("Waystones can only be used once")
        }) ?? true)

        let analysis = WaystoneAnalyzer.analyze(text)
        XCTAssertNotNil(analysis)
        XCTAssertEqual(analysis?.tier, 15)
        XCTAssertEqual(analysis?.areaLevel, 79)
        XCTAssertEqual(analysis?.rarity, 37)
        XCTAssertEqual(analysis?.packSize, 9)
        XCTAssertEqual(analysis?.mods.count, 8)
        XCTAssertTrue(analysis?.mods.contains(where: { $0.text.contains("Ignited Ground") }) ?? false)
        XCTAssertTrue(analysis?.warnings.contains(where: { $0.contains("Ignited Ground") }) ?? false)
        XCTAssertTrue(analysis?.warnings.contains(where: { $0.contains("Elemental Ailment Application") }) ?? false)
    }

    func testParseMagicWaystoneSingleLine() {
        let text = """
        Item Class: Waystones
        Rarity: Magic
        Shattering Waystone (Tier 2) of Flames
        --------
        Revives Available: 4 (augmented)
        Monster Rarity: +19% (augmented)
        --------
        Explicit Modifiers:
        20% increased Quantity of Items found in this Area
        """

        let item = ItemParser.parse(text)
        XCTAssertNotNil(item)
        XCTAssertEqual(item?.rarity, .waystone)
        XCTAssertEqual(item?.waystoneTier, 2)
        XCTAssertEqual(item?.waystoneRevives, 4)
        XCTAssertEqual(item?.waystoneMonsterRarity, 19)
        XCTAssertEqual(item?.explicitMods.count, 1)
    }
}

final class PriceMathTests: XCTestCase {

    func testPriceAggregation() {
        let a = PriceMath.aggregate([(4.0, "alch"), (2.0, "alch"), (3.0, "alch"), (50.0, "chaos")])
        XCTAssertEqual(a.currency, "alch") // dominant = alch (3 vs 1)
        XCTAssertEqual(a.min, 2.0)
        XCTAssertEqual(a.max, 4.0)
        XCTAssertEqual(a.median, 3.0)
        XCTAssertEqual(a.mean, 3.0)
    }

    func testPriceAggregationEmpty() {
        let a = PriceMath.aggregate([])
        XCTAssertNil(a.median)
        XCTAssertNil(a.currency)
        XCTAssertNil(a.min)
        XCTAssertNil(a.max)
        XCTAssertNil(a.mean)
    }

    func testPriceAggregationEvenCount() {
        let a = PriceMath.aggregate([(1.0, "chaos"), (3.0, "chaos")])
        XCTAssertEqual(a.median, 2.0)
        XCTAssertEqual(a.mean, 2.0)
        XCTAssertEqual(a.currency, "chaos")
    }

    // Realistic fetch payload: `ilvl` (not `itemLevel`), numeric `amount`, and a listing wrapper.
    func testFetchDecodeRealisticFixture() throws {
        let json = """
        {"result":[{"id":"x","listing":{"price":{"type":"~b/o","amount":2,"currency":"alch"},"account":{"name":"a","lastCharacterName":"c"},"whisper":"@c hi"},"item":{"name":"Viper Ward","typeLine":"Expert Hexer's Robe","baseType":"Expert Hexer's Robe","ilvl":78,"explicitMods":["+45 to maximum Life"]}}]}
        """
        let decoded = try JSONDecoder().decode(TradeFetchResult.self, from: Data(json.utf8))
        XCTAssertEqual(decoded.result.count, 1)
        let listing = decoded.result[0]
        XCTAssertEqual(listing.id, "x")
        XCTAssertEqual(listing.listing.price?.amount, 2)
        XCTAssertEqual(listing.listing.price?.currency, "alch")
        XCTAssertEqual(listing.listing.whisper, "@c hi")
        XCTAssertEqual(listing.listing.account?.lastCharacterName, "c")
        XCTAssertEqual(listing.item.name, "Viper Ward")
        XCTAssertEqual(listing.item.typeLine, "Expert Hexer's Robe")
        XCTAssertEqual(listing.item.itemLevel, 78)
        XCTAssertEqual(listing.item.explicitMods, ["+45 to maximum Life"])
    }

    // Mixed property value types ([String, Int]) and odd field shapes must not blank the prices.
    func testFetchDecodeToleratesPropertyValuesAndMissingFields() throws {
        let json = """
        {"result":[
          {"id":"a","listing":{"price":{"type":"~b/o","amount":"3.5","currency":"divine"},"account":{"name":"a"}},"item":{"name":"Ring","typeLine":"Gold Ring","properties":[{"name":"Quality","values":[["+20%",1]],"displayMode":0,"type":6}],"ilvl":80}},
          {"id":"b","listing":{"price":{"type":"~b/o","amount":5,"currency":"chaos"}},"item":{"name":"Ring","typeLine":"Gold Ring"}},
          {"id":"c","listing":{},"item":{}}
        ]}
        """
        let decoded = try JSONDecoder().decode(TradeFetchResult.self, from: Data(json.utf8))
        XCTAssertEqual(decoded.result.count, 3)
        XCTAssertEqual(decoded.result[0].listing.price?.amount, 3.5)
        XCTAssertEqual(decoded.result[0].item.itemLevel, 80)
        XCTAssertEqual(decoded.result[0].item.properties?.first?.values, [["+20%", "1"]])
        XCTAssertEqual(decoded.result[1].listing.price?.amount, 5)
        XCTAssertNil(decoded.result[2].listing.price?.amount)
    }

    func testBaseStatFiltersMapFromEditorRows() {
        var rows = BaseStatFilter.hydrated(from: nil)
        rows[4].min = "400" // Evasion, user-edited; max left blank
        let filters = BaseStatFilters(filters: rows)
        XCTAssertEqual(filters.ev?.min, 400)
        XCTAssertNil(filters.ev?.max)
        XCTAssertNil(filters.dps)
        XCTAssertFalse(filters.isEmpty)
        XCTAssertTrue(BaseStatFilters(filters: BaseStatFilter.hydrated(from: nil)).isEmpty)
    }

    func testParseHybridTwoLineModifierStaysSeparate() {
        let text = """
        Item Class: Helmets
        Rarity: Rare
        Doom Crown
        Expert Hexer's Crown
        --------
        Item Level: 80
        --------
        { Prefix Modifier "Bishop's" (Tier: 3) — Life, Defences }
        27(27-32)% increased Energy Shield
        +31(26-32) to maximum Life
        { Suffix Modifier "of the Prism" (Tier: 4) }
        +12(10-15)% to all Elemental Resistances
        """
        let item = ItemParser.parse(text)
        XCTAssertNotNil(item)
        XCTAssertEqual(item?.explicitMods.count, 3)
        XCTAssertEqual(item?.explicitMods[0].text, "27% increased Energy Shield")
        XCTAssertEqual(item?.explicitMods[0].tier, 3)
        XCTAssertEqual(item?.explicitMods[1].text, "+31 to maximum Life")
        XCTAssertEqual(item?.explicitMods[1].tier, 3)
        XCTAssertEqual(item?.explicitMods[2].text, "+12% to all Elemental Resistances")
        XCTAssertEqual(item?.explicitMods[2].tier, 4)
    }

    func testPriceMathTwoListings() {
        let aggregate = PriceMath.aggregate([(10, "chaos"), (20, "chaos")])
        XCTAssertEqual(aggregate.currency, "chaos")
        XCTAssertEqual(aggregate.min, 10)
        XCTAssertEqual(aggregate.max, 20)
        XCTAssertEqual(aggregate.median, 15)
        XCTAssertEqual(aggregate.mean, 15)
    }

    func testParseBloodlettingDaggerWrappedImplicitAdvanced() {
        let text = """
        Item Class: Daggers
        Rarity: Rare
        Bloodletting
        Bloodletting Dagger
        --------
        Physical Damage: 13-34
        Critical Hit Chance: 15.00%
        Attacks per Second: 1.70
        --------
        Item Level: 80
        --------
        { Implicit Modifier }
        Ambushing Hits with this Weapon inflict Corrupted Blood on
        Hit equal to 33(21-37)% of Damage dealt
        --------
        { Prefix Modifier "Hale" (Tier: 3) — Life }
        +45(40-49) to maximum Life
        """
        let item = ItemParser.parse(text)
        XCTAssertNotNil(item)
        XCTAssertEqual(item?.implicitMods.count, 1)
        XCTAssertEqual(item?.implicitMods.first?.text, "Ambushing Hits with this Weapon inflict Corrupted Blood on Hit equal to 33% of Damage dealt")
        XCTAssertEqual(item?.implicitMods.first?.values, [33])
        XCTAssertEqual(item?.explicitMods.count, 1)
    }

    func testParseBloodlettingDaggerWrappedImplicitSimple() {
        let text = """
        Rarity: Rare
        Bloodletting
        Bloodletting Dagger
        --------
        Item Level: 80
        --------
        Implicit:
        Ambushing Hits with this Weapon inflict Corrupted Blood on
        Hit equal to 33% of Damage dealt
        --------
        Explicit Modifiers:
        +45 to maximum Life
        +30% to Cold Resistance
        """
        let item = ItemParser.parse(text)
        XCTAssertNotNil(item)
        XCTAssertEqual(item?.implicitMods.count, 1)
        XCTAssertEqual(item?.implicitMods.first?.text, "Ambushing Hits with this Weapon inflict Corrupted Blood on Hit equal to 33% of Damage dealt")
        XCTAssertEqual(item?.explicitMods.count, 2)
    }

    func testStatTemplatesSegmentWrappedVsHybrid() {
        let templates = StatTemplates.shared
        templates.update([
            "#% increased Energy Shield",
            "# to maximum Life",
            "Ambushing Hits with this Weapon inflict Corrupted Blood on Hit equal to #% of Damage dealt",
        ])

        let hybrid = templates.segment([
            "27% increased Energy Shield",
            "+31 to maximum Life",
        ])
        XCTAssertEqual(hybrid.count, 2)

        let wrapped = templates.segment([
            "Ambushing Hits with this Weapon inflict Corrupted Blood on",
            "Hit equal to 33% of Damage dealt",
        ])
        XCTAssertEqual(wrapped.count, 1)
        XCTAssertEqual(wrapped.first?.joined(separator: " "),
                       "Ambushing Hits with this Weapon inflict Corrupted Blood on Hit equal to 33% of Damage dealt")
    }
}
