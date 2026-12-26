import SwiftUI
import AppKit

struct CraftView: View {
    @State private var pasteContent = ""
    @State private var parsedItem: ParsedItem?
    @State private var recipes: [CraftRecipe] = []
    @State private var selectedRecipe: CraftRecipe?
    @State private var craftPlan: CraftPlan?
    @State private var totalCost: Double?
    @State private var allRecipes: [CraftRecipe] = []

    var body: some View {
        VStack(spacing: 0) {
            // Input
            VStack(spacing: 8) {
                HStack {
                    Text("Craft Helper")
                        .font(.headline)
                        .foregroundColor(.white)
                    Spacer()
                    Button(action: pasteFromClipboard) {
                        Label("Paste", systemImage: "doc.on.clipboard")
                            .font(.caption)
                    }
                    .buttonStyle(.bordered)
                    .tint(Theme.accent)
                }

                TextEditor(text: $pasteContent)
                    .font(.system(.caption, design: .monospaced))
                    .frame(height: 60)
                    .scrollContentBackground(.hidden)
                    .background(Theme.surface)
                    .cornerRadius(6)
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(Theme.border, lineWidth: 1))
                    .foregroundColor(Theme.textPrimary)
                    .onChange(of: pasteContent) { _, newValue in
                        parsedItem = ItemParser.parse(newValue)
                        if let item = parsedItem {
                            filterRecipes(for: item)
                        }
                    }
            }
            .padding(12)
            .background(Theme.surfaceHigh)

            Divider().background(Theme.border)

            // Content
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if let item = parsedItem {
                        itemHeader(item)
                    }

                    if let plan = craftPlan, let recipe = selectedRecipe {
                        recipeDetailView(recipe: recipe, plan: plan)
                    } else if !recipes.isEmpty {
                        recipeListView
                    } else if parsedItem != nil {
                        Text("No matching recipes for this item type")
                            .foregroundColor(Theme.textMuted)
                            .frame(maxWidth: .infinity)
                            .padding()
                    } else {
                        emptyStateView
                    }
                }
                .padding(12)
            }
        }
        .background(Theme.background)
        .onAppear {
            loadDefaultRecipes()
            pasteFromClipboard()
        }
    }

    // MARK: - Item header

    private func itemHeader(_ item: ParsedItem) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(item.name)
                .font(.headline)
                .foregroundColor(rarityColor(item.rarity))
            if item.baseType != item.name {
                Text(item.baseType)
                    .font(.subheadline)
                    .foregroundColor(Theme.textSecondary)
            }
            if let ilvl = item.itemLevel {
                Text("iLvl: \(ilvl)")
                    .font(.caption)
                    .foregroundColor(Theme.textMuted)
            }
        }
    }

    // MARK: - Recipe list

    private var recipeListView: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Matching Recipes")
                .font(.headline)
                .foregroundColor(Theme.textPrimary)

            ForEach(recipes) { recipe in
                recipeCard(recipe)
            }
        }
    }

    private func recipeCard(_ recipe: CraftRecipe) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(recipe.name)
                        .font(.subheadline)
                        .foregroundColor(Theme.accent)
                    Text(recipe.description)
                        .font(.caption)
                        .foregroundColor(Theme.textSecondary)
                }
                Spacer()
                if let cost = totalCost, cost > 0 {
                    Text("\(priceFormat(cost))c")
                        .font(.caption)
                        .foregroundColor(Theme.chaos)
                }
            }

            // Steps preview
            ForEach(recipe.steps) { step in
                HStack(spacing: 8) {
                    Text("\(step.order).")
                        .font(.caption2)
                        .foregroundColor(Theme.textMuted)
                    Text(step.displayAction)
                        .font(.caption)
                        .foregroundColor(Theme.textPrimary)
                    Text("×\(step.quantity)")
                        .font(.caption2)
                        .foregroundColor(Theme.accentDim)
                    if let note = step.note {
                        Text("— \(note)")
                            .font(.caption2)
                            .foregroundColor(Theme.textMuted)
                    }
                }
            }

            if let notes = recipe.notes {
                Text(notes)
                    .font(.caption2)
                    .foregroundColor(Theme.textMuted)
                    .padding(.top, 4)
            }

            // Select button
            Button(action: {
                selectedRecipe = recipe
                craftPlan = CraftPlan(recipe: recipe)
            }) {
                Label("Use This Recipe", systemImage: "checkmark")
                    .font(.caption)
            }
            .buttonStyle(.bordered)
            .tint(Theme.accent)
        }
        .padding(10)
        .background(Theme.surface)
        .cornerRadius(8)
    }

    // MARK: - Recipe detail

    private func recipeDetailView(recipe: CraftRecipe, plan: CraftPlan) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            // Back button
            Button(action: {
                selectedRecipe = nil
                craftPlan = nil
            }) {
                Label("Back to Recipes", systemImage: "chevron.left")
                    .font(.caption)
            }
            .buttonStyle(.plain)
            .foregroundColor(Theme.accent)

            Text(recipe.name)
                .font(.title3)
                .foregroundColor(Theme.accent)
            Text(recipe.description)
                .font(.body)
                .foregroundColor(Theme.textSecondary)

            if let cost = totalCost, cost > 0 {
                HStack {
                    Text("Estimated Cost:")
                        .font(.headline)
                        .foregroundColor(Theme.textPrimary)
                    Text("\(priceFormat(cost)) chaos")
                        .font(.headline)
                        .foregroundColor(Theme.chaos)
                }
            }

            // Steps as checklist
            Text("Steps")
                .font(.headline)
                .foregroundColor(Theme.textPrimary)

            ForEach(recipe.steps) { step in
                HStack(alignment: .top, spacing: 10) {
                    Button(action: {
                        toggleStep(step.order)
                    }) {
                        Image(systemName: plan.progress.contains(step.order) ? "checkmark.circle.fill" : "circle")
                            .font(.title3)
                            .foregroundColor(plan.progress.contains(step.order) ? Theme.off : Theme.textMuted)
                    }
                    .buttonStyle(.plain)

                    VStack(alignment: .leading, spacing: 2) {
                        Text(step.displayAction)
                            .font(.subheadline)
                            .foregroundColor(plan.progress.contains(step.order) ? Theme.textSecondary : Theme.textPrimary)
                            .strikethrough(plan.progress.contains(step.order))
                        HStack {
                            Text("×\(step.quantity)")
                                .font(.caption)
                                .foregroundColor(Theme.accentDim)
                            if let note = step.note {
                                Text("— \(note)")
                                    .font(.caption)
                                    .foregroundColor(Theme.textMuted)
                            }
                        }
                    }
                }
            }

            if plan.isComplete {
                VStack(spacing: 4) {
                    Image(systemName: "checkmark.seal.fill")
                        .font(.largeTitle)
                        .foregroundColor(Theme.off)
                    Text("Craft Complete!")
                        .foregroundColor(Theme.off)
                }
                .frame(maxWidth: .infinity)
                .padding()
            }

            if let notes = recipe.notes {
                Text(notes)
                    .font(.caption)
                    .foregroundColor(Theme.textMuted)
                    .padding(.top, 4)
            }
        }
    }

    // MARK: - Empty

    private var emptyStateView: some View {
        VStack(spacing: 16) {
            Image(systemName: "hammer")
                .font(.system(size: 40))
                .foregroundColor(Theme.textMuted)
            Text("Paste an item to find matching crafting recipes")
                .foregroundColor(Theme.textMuted)
                .multilineTextAlignment(.center)
            Text("Or browse all recipes below — paste is optional")
                .font(.caption)
                .foregroundColor(Theme.textMuted)

            // Show all recipes even without an item
            if !recipes.isEmpty {
                recipeListView
                    .padding(.top)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 30)
    }

    // MARK: - Actions

    private func pasteFromClipboard() {
        guard let text = NSPasteboard.general.string(forType: .string) else { return }
        pasteContent = text
        if let item = ItemParser.parse(text) {
            parsedItem = item
            filterRecipes(for: item)
        }
    }

    private func filterRecipes(for item: ParsedItem) {
        recipes = allRecipes.filter { recipe in
            if recipe.targetItemTypes.isEmpty { return true }
            let baseKey = item.baseType.lowercased()
            return recipe.targetItemTypes.contains { baseKey.contains($0.lowercased()) }
        }
    }

    private func toggleStep(_ order: Int) {
        guard var plan = craftPlan else { return }
        if plan.progress.contains(order) {
            plan.progress.remove(order)
        } else {
            plan.progress.insert(order)
        }
        craftPlan = plan
    }

    private func loadDefaultRecipes() {
        // Default recipes from the CraftPlanner
        allRecipes = [
            CraftRecipe(
                id: "magic_to_rare", name: "Magic → Rare",
                description: "Turn a magic item with one good mod into a rare",
                targetItemTypes: [], targetRarity: "magic",
                steps: [
                    CraftStep(order: 1, action: "Orb of Transmutation", target: nil, quantity: 1, note: "Make the item magic"),
                    CraftStep(order: 2, action: "Orb of Augmentation", target: nil, quantity: 1, note: "Add a second mod"),
                    CraftStep(order: 3, action: "Regal Orb", target: nil, quantity: 1, note: "Upgrade to rare"),
                    CraftStep(order: 4, action: "Exalted Orb", target: nil, quantity: 3, note: "Fill remaining mod slots"),
                ],
                notes: "Use when you have a magic item with a good mod you want to build on."
            ),
            CraftRecipe(
                id: "reroll_rare", name: "Reroll Rare",
                description: "Reroll all explicit modifiers on a rare item",
                targetItemTypes: [], targetRarity: "rare",
                steps: [
                    CraftStep(order: 1, action: "Chaos Orb", target: nil, quantity: 1, note: "Rerolls all explicit modifiers"),
                ],
                notes: "Repeat until you hit desirable mods."
            ),
            CraftRecipe(
                id: "upgrade_normal", name: "Normal → Rare",
                description: "Full craft: normal white item to a 6-mod rare",
                targetItemTypes: [], targetRarity: "normal",
                steps: [
                    CraftStep(order: 1, action: "Orb of Transmutation", target: nil, quantity: 1, note: "Normal → Magic"),
                    CraftStep(order: 2, action: "Orb of Augmentation", target: nil, quantity: 1, note: "Add second mod"),
                    CraftStep(order: 3, action: "Regal Orb", target: nil, quantity: 1, note: "Magic → Rare"),
                    CraftStep(order: 4, action: "Exalted Orb", target: nil, quantity: 3, note: "Fill mod slots"),
                ],
                notes: "Best on a high item level base. Check the mod pool first."
            ),
            CraftRecipe(
                id: "remove_mod", name: "Remove a Mod",
                description: "Remove one random explicit modifier",
                targetItemTypes: [], targetRarity: "rare",
                steps: [
                    CraftStep(order: 1, action: "Orb of Annulment", target: nil, quantity: 1, note: "Removes one random mod"),
                ],
                notes: "Risk: may remove your best mod."
            ),
            CraftRecipe(
                id: "corrupt", name: "Corrupt Item",
                description: "Vaal the item for special outcomes",
                targetItemTypes: [], targetRarity: "rare",
                steps: [
                    CraftStep(order: 1, action: "Vaal Orb", target: nil, quantity: 1, note: "Irreversible — cannot modify after"),
                ],
                notes: "Possible outcomes: nothing, implicit, reroll rare, or brick."
            ),
            CraftRecipe(
                id: "add_exalt", name: "Add Mod to Rare",
                description: "Add a random mod to an open affix slot",
                targetItemTypes: [], targetRarity: "rare",
                steps: [
                    CraftStep(order: 1, action: "Exalted Orb", target: nil, quantity: 1, note: "Adds one random mod"),
                ],
                notes: "Check how many prefixes/suffixes the item has first."
            ),
        ]
        recipes = allRecipes
    }

    private func rarityColor(_ rarity: ParsedItem.Rarity) -> Color {
        switch rarity {
        case .normal: Theme.normal
        case .magic: Theme.magic
        case .rare: Theme.rare
        case .unique: Theme.unique
        case .currency: Theme.currency
        case .gem: Theme.gem
        case .waystone: Theme.magic
        case .unknown: Theme.textPrimary
        }
    }

    private func priceFormat(_ value: Double) -> String {
        if value >= 100 { return String(format: "%.0f", value) }
        if value >= 1 { return String(format: "%.1f", value) }
        return String(format: "%.2f", value)
    }
}
