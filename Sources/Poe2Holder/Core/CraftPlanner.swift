import Foundation

// MARK: - Craft Models

struct CraftRecipe: Identifiable, Codable, Equatable {
    var id: String
    var name: String
    var description: String
    var targetItemTypes: [String] // item base/category keywords
    var targetRarity: String? // "rare", "magic", etc.
    var steps: [CraftStep]
    var notes: String?
}

struct CraftStep: Identifiable, Codable, Equatable {
    var id: String { "\(order)_\(action)" }
    var order: Int
    var action: String // e.g., "Orb of Transmutation", "Regal Orb", "Exalted Orb"
    var target: String? // what mod you're aiming for
    var quantity: Int
    var note: String?

    var displayAction: String {
        if let target = target {
            return "\(action) → \(target)"
        }
        return action
    }
}

struct CraftPlan {
    var recipe: CraftRecipe
    var progress: Set<Int> = [] // completed step orders
    var totalChaosCost: Double?
    var note: String?

    var isComplete: Bool {
        progress.count == recipe.steps.count
    }
}

// MARK: - Planner

/// Loads curated crafting recipes and estimates costs.
actor CraftPlanner {
    private let scoutClient: Poe2ScoutClient
    private let cache: CacheStore
    private var recipes: [CraftRecipe] = []

    init(scoutClient: Poe2ScoutClient, cache: CacheStore) {
        self.scoutClient = scoutClient
        self.cache = cache
    }

    /// Load recipes from bundled JSON and merge any user custom recipes from cache
    func loadRecipes() async {
        // Load bundled recipes
        if let bundled = loadBundledRecipes() {
            recipes = bundled
        }

        // Merge user recipes from cache
        if let userRecipes: [CraftRecipe] = await cache.get("craft:user_recipes", as: [CraftRecipe].self) {
            for recipe in userRecipes {
                if !recipes.contains(where: { $0.id == recipe.id }) {
                    recipes.append(recipe)
                }
            }
        }
    }

    /// Find recipes matching a parsed item
    func matchingRecipes(for item: ParsedItem) -> [CraftRecipe] {
        let baseTypeKey = item.baseType.lowercased()
        let rarityKey = item.rarity.rawValue.lowercased()

        return recipes.filter { recipe in
            // Match item type
            let typeMatch = recipe.targetItemTypes.isEmpty || recipe.targetItemTypes.contains { type in
                baseTypeKey.contains(type.lowercased())
            }

            // Match rarity
            let rarityMatch: Bool
            if let targetRarity = recipe.targetRarity {
                rarityMatch = targetRarity.lowercased() == rarityKey
            } else {
                rarityMatch = true
            }

            return typeMatch && rarityMatch
        }
    }

    /// Get all available recipes
    func allRecipes() -> [CraftRecipe] {
        recipes
    }

    /// Calculate total cost for a recipe in chaos
    func calculateCost(_ recipe: CraftRecipe) async -> Double {
        var total: Double = 0

        for step in recipe.steps {
            if step.quantity > 0 {
                // Try to get the chaos value for this currency
                let chaosVal = await scoutClient.chaosEquivalent(
                    amount: Double(step.quantity),
                    currency: step.action
                )
                total += chaosVal ?? 0
            }
        }

        return total
    }

    // MARK: - Bundled recipes

    private func loadBundledRecipes() -> [CraftRecipe]? {
        // The recipes are bundled as Resources/recipes.json
        guard let url = Bundle.main.url(forResource: "recipes", withExtension: "json"),
              let data = try? Data(contentsOf: url) else {
            return defaultRecipes()
        }
        return try? JSONDecoder().decode([CraftRecipe].self, from: data)
    }

    /// Fallback built-in recipes
    private func defaultRecipes() -> [CraftRecipe] {
        [
            CraftRecipe(
                id: "magic_to_rare",
                name: "Magic → Rare",
                description: "Turn a magic item with one good mod into a rare",
                targetItemTypes: [],
                targetRarity: "magic",
                steps: [
                    CraftStep(order: 1, action: "Orb of Transmutation", target: nil, quantity: 1, note: "Make the item magic"),
                    CraftStep(order: 2, action: "Orb of Augmentation", target: nil, quantity: 1, note: "Add a second mod if needed"),
                    CraftStep(order: 3, action: "Regal Orb", target: nil, quantity: 1, note: "Upgrade to rare, adding one mod"),
                    CraftStep(order: 4, action: "Exalted Orb", target: nil, quantity: 3, note: "Fill remaining mod slots"),
                ],
                notes: "Use when you have a magic item with a good mod you want to build on."
            ),
            CraftRecipe(
                id: "reroll_rare",
                name: "Reroll Rare Mods",
                description: "Reroll the explicit mods on a rare item",
                targetItemTypes: [],
                targetRarity: "rare",
                steps: [
                    CraftStep(order: 1, action: "Chaos Orb", target: nil, quantity: 1, note: "Rerolls all explicit modifiers"),
                ],
                notes: "Repeat until you hit desirable mods. Use sparingly — chaos can be better spent on trade."
            ),
            CraftRecipe(
                id: "craft_suffix_prefix",
                name: "Add Crafted Mod",
                description: "Add or replace a crafted (bench) modifier",
                targetItemTypes: [],
                targetRarity: "rare",
                steps: [
                    CraftStep(order: 1, action: "Orb of Annulment", target: nil, quantity: 1, note: "Remove a crafted mod first if one exists — not always needed"),
                    CraftStep(order: 2, action: "Exalted Orb", target: nil, quantity: 1, note: "Add from crafting bench"),
                ],
                notes: "You can replace the bench mod at any time with a different one."
            ),
            CraftRecipe(
                id: "upgrade_normal_to_rare",
                name: "Normal → Rare",
                description: "Full craft: normal white item to a 6-mod rare",
                targetItemTypes: [],
                targetRarity: "normal",
                steps: [
                    CraftStep(order: 1, action: "Orb of Transmutation", target: nil, quantity: 1, note: "Normal → Magic (1 mod)"),
                    CraftStep(order: 2, action: "Orb of Augmentation", target: nil, quantity: 1, note: "Add second mod"),
                    CraftStep(order: 3, action: "Regal Orb", target: nil, quantity: 1, note: "Magic → Rare (3 mods)"),
                    CraftStep(order: 4, action: "Exalted Orb", target: nil, quantity: 3, note: "Fill remaining 3 mod slots"),
                    CraftStep(order: 5, action: "Vaal Orb", target: nil, quantity: 0, note: "Optional: corrupt for special outcome"),
                ],
                notes: "Best on a high item level base. Check the mod pool first."
            ),
            CraftRecipe(
                id: "add_mod_empty_prefix_suffix",
                name: "Add Mod to Rare",
                description: "Add a mod to a rare with an open prefix or suffix",
                targetItemTypes: [],
                targetRarity: "rare",
                steps: [
                    CraftStep(order: 1, action: "Exalted Orb", target: nil, quantity: 1, note: "Adds one random mod to an open affix slot"),
                ],
                notes: "Check how many prefixes/suffixes the item already has before exalting."
            ),
            CraftRecipe(
                id: "remove_mod",
                name: "Remove a Mod",
                description: "Remove one random explicit modifier",
                targetItemTypes: [],
                targetRarity: "rare",
                steps: [
                    CraftStep(order: 1, action: "Orb of Annulment", target: nil, quantity: 1, note: "Removes one random explicit mod"),
                ],
                notes: "Risk: may remove your best mod. Use on items with 4+ mods where losing one is acceptable."
            ),
            CraftRecipe(
                id: "corrupt_item",
                name: "Corrupt Item",
                description: "Vaal the item for a chance at special implicit or mods",
                targetItemTypes: [],
                targetRarity: "rare",
                steps: [
                    CraftStep(order: 1, action: "Vaal Orb", target: nil, quantity: 1, note: "Corrupts the item — irreversible"),
                ],
                notes: "Possible outcomes: nothing, add corrupted implicit, reroll to rare with corrupted mods, destroy. Cannot modify after."
            ),
        ]
    }
}
