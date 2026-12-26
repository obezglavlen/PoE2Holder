import SwiftUI
import AppKit

// MARK: - Shared helpers

func rarityColor(_ rarity: ParsedItem.Rarity) -> Color {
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

func tierColor(_ tier: Int) -> Color {
    let idx = min(max(tier, 0), Theme.tierColors.count - 1)
    return Theme.tierColors[idx]
}

func formatPrice(_ value: Double) -> String {
    if value >= 100 { return String(format: "%.0f", value) }
    if value >= 1 { return String(format: "%.1f", value) }
    return String(format: "%.2f", value)
}

/// Mod text with numeric values highlighted in gold.
func highlightedModText(_ text: String) -> AttributedString {
    var result = AttributedString()
    guard let regex = try? NSRegularExpression(pattern: #"-?\d+(?:\.\d+)?"#) else {
        return AttributedString(text)
    }
    let ns = text as NSString
    var cursor = 0
    for match in regex.matches(in: text, range: NSRange(location: 0, length: ns.length)) {
        if match.range.location > cursor {
            result += AttributedString(ns.substring(with: NSRange(location: cursor, length: match.range.location - cursor)))
        }
        var numberPart = AttributedString(ns.substring(with: match.range))
        numberPart.foregroundColor = Theme.accent
        numberPart.font = .system(.callout, weight: .semibold)
        result += numberPart
        cursor = match.range.location + match.range.length
    }
    if cursor < ns.length {
        result += AttributedString(ns.substring(from: cursor))
    }
    return result
}

/// True when the item needs at least one toggled mod for a mod-based search.
func requiresModSelection(_ item: ParsedItem) -> Bool {
    switch item.rarity {
    case .rare, .magic, .waystone: true
    default: false
    }
}

/// Indices into `BaseStatFilter.labels` for the base stats that exist on this item.
func relevantBaseStatIndices(for item: ParsedItem?) -> [Int] {
    guard let item else { return [] }
    var indices: [Int] = []
    // Weapons: DPS, pDPS, eDPS
    if item.dps != nil || item.physicalDPS != nil || item.elementalDPS != nil || item.attacksPerSecond != nil {
        indices.append(contentsOf: [0, 1, 2])
    }
    if item.armour != nil { indices.append(3) }
    if item.evasion != nil { indices.append(4) }
    if item.energyShield != nil { indices.append(5) }
    return indices
}

// MARK: - Base stat filters

/// One editable base-stat threshold row (min/max as typed by the user).
struct BaseStatFilter: Equatable {
    var min: String = ""
    var max: String = ""
    var enabled: Bool = true

    func range(parse: (String) -> Double? = { Double($0.trimmingCharacters(in: .whitespaces)) }) -> TradeQuery.RangeFilter? {
        if !enabled { return nil }
        let lo = min.isEmpty ? nil : parse(min)
        let hi = max.isEmpty ? nil : parse(max)
        if lo == nil && hi == nil { return nil }
        return TradeQuery.RangeFilter(min: lo, max: hi)
    }
}

extension BaseStatFilter {
    /// Fixed row order, matching the trade API keys in `BaseStatFilters`.
    static let labels = ["DPS", "pDPS", "eDPS", "Armour", "Evasion", "Energy Shield"]

    /// Pre-fill the 6 rows from the parsed item's derived stats (-10% / +10%), leaving missing stats blank.
    static func hydrated(from item: ParsedItem?) -> [BaseStatFilter] {
        func stat(_ value: Int?) -> Double? { value.map { Double($0) } }
        let values: [Double?] = [
            item?.dps,
            item?.physicalDPS,
            item?.elementalDPS,
            stat(item?.armour),
            stat(item?.evasion),
            stat(item?.energyShield),
        ]
        return labels.indices.map { index in
            guard let value = values[index] else { return BaseStatFilter() }
            return BaseStatFilter(
                min: String(Int((value * 0.9).rounded(.down))),
                max: String(Int((value * 1.1).rounded(.up)))
            )
        }
    }
}

/// Editable min/max rows for the item's relevant base stats, shared by PriceCheckView and the floating panel.
struct BaseStatsEditorView: View {
    let filters: [BaseStatFilter]
    let indices: [Int]
    let onChange: (Int, String, String) -> Void

    var body: some View {
        if !indices.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Text("Base stats")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Theme.textPrimary)

                ForEach(indices.sorted(), id: \.self) { index in
                    HStack(spacing: 6) {
                        Text(BaseStatFilter.labels[index])
                            .font(.caption)
                            .foregroundStyle(Theme.textSecondary)
                            .frame(width: 86, alignment: .leading)
                        TextField("Min", text: textBinding(index, keyPath: \.min))
                            .textFieldStyle(.roundedBorder)
                            .controlSize(.small)
                            .font(.caption)
                        TextField("Max", text: textBinding(index, keyPath: \.max))
                            .textFieldStyle(.roundedBorder)
                            .controlSize(.small)
                            .font(.caption)
                    }
                }
            }
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.surface)
            .clipShape(RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(Theme.border, lineWidth: 1))
        }
    }

    private func textBinding(_ index: Int, keyPath: WritableKeyPath<BaseStatFilter, String>) -> Binding<String> {
        Binding(
            get: { filters.indices.contains(index) ? filters[index][keyPath: keyPath] : "" },
            set: { newValue in
                guard filters.indices.contains(index) else { return }
                var updated = filters[index]
                updated[keyPath: keyPath] = newValue
                onChange(index, updated.min, updated.max)
            }
        )
    }
}

/// Read-only base stat values for the item's relevant stats, styled like `BaseStatsEditorView`.
struct BaseStatsReadOnlyView: View {
    let item: ParsedItem

    var body: some View {
        let indices = relevantBaseStatIndices(for: item)
        if !indices.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Text("Base stats")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Theme.textPrimary)

                ForEach(indices, id: \.self) { index in
                    if let text = value(index) {
                        HStack(spacing: 6) {
                            Text(BaseStatFilter.labels[index])
                                .font(.caption)
                                .foregroundStyle(Theme.textSecondary)
                            Spacer()
                            Text(text)
                                .font(.callout.weight(.semibold))
                                .foregroundStyle(Theme.accent)
                        }
                    }
                }
            }
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.surface)
            .clipShape(RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(Theme.border, lineWidth: 1))
        }
    }

    private func value(_ index: Int) -> String? {
        switch index {
        case 0: return item.dps.map { String(format: "%.0f", $0) }
        case 1: return item.physicalDPS.map { String(format: "%.0f", $0) }
        case 2: return item.elementalDPS.map { String(format: "%.0f", $0) }
        case 3: return item.armour.map { String($0) }
        case 4: return item.evasion.map { String($0) }
        case 5: return item.energyShield.map { String($0) }
        default: return nil
        }
    }
}

// MARK: - Item card

/// Rarity-colored item header with iLvl/corrupted badges and equipment stat badges.
struct ItemCardView: View {
    let item: ParsedItem

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top, spacing: 8) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(item.name)
                        .font(.title3.weight(.semibold))
                        .foregroundStyle(rarityColor(item.rarity))
                    if item.baseType != item.name {
                        Text(item.baseType)
                            .font(.subheadline)
                            .foregroundStyle(Theme.textSecondary)
                    }
                }
                Spacer(minLength: 8)
                VStack(alignment: .trailing, spacing: 4) {
                    if let ilvl = item.itemLevel {
                        badge("iLvl \(ilvl)", color: Theme.accent)
                    }
                    if let quality = item.quality, quality > 0 {
                        badge("Q \(quality)%", color: Theme.textSecondary)
                    }
                    if item.corrupted {
                        badge("Corrupted", color: Theme.corrupted)
                    }
                }
            }

            if hasStats {
                statRow
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            LinearGradient(
                colors: [rarityColor(item.rarity).opacity(0.12), Theme.surface],
                startPoint: .topLeading,
                endPoint: .bottomTrailing
            )
        )
        .clipShape(RoundedRectangle(cornerRadius: 10))
        .overlay(
            RoundedRectangle(cornerRadius: 10)
                .stroke(rarityColor(item.rarity).opacity(0.35), lineWidth: 1)
        )
    }

    private var hasStats: Bool {
        item.dps != nil || item.armour != nil || item.evasion != nil || item.energyShield != nil
            || item.blockChance != nil || item.spirit != nil || item.ward != nil
            || item.waystoneTier != nil || item.waystoneAreaLevel != nil
    }

    @ViewBuilder
    private var statRow: some View {
        HStack(spacing: 6) {
            if let dps = item.dps { statBadge("DPS", String(format: "%.0f", dps), Theme.accent) }
            if let armour = item.armour { statBadge("Armour", "\(armour)", .orange) }
            if let evasion = item.evasion { statBadge("Evasion", "\(evasion)", .green) }
            if let es = item.energyShield { statBadge("ES", "\(es)", .cyan) }
            if let ward = item.ward { statBadge("Ward", "\(ward)", Theme.magic) }
            if let block = item.blockChance { statBadge("Block", "\(block)%", Theme.magic) }
            if let spirit = item.spirit { statBadge("Spirit", "\(spirit)", Theme.unique) }
            if let tier = item.waystoneTier { statBadge("Tier", "\(tier)", Theme.accent) }
            if let area = item.waystoneAreaLevel { statBadge("Area", "\(area)", Theme.textSecondary) }
        }
    }

    private func statBadge(_ label: String, _ value: String, _ color: Color) -> some View {
        VStack(spacing: 1) {
            Text(value)
                .font(.callout.weight(.bold))
                .foregroundStyle(color)
            Text(label)
                .font(.system(size: 9, weight: .medium))
                .foregroundStyle(Theme.textMuted)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .background(Theme.background.opacity(0.55))
        .clipShape(RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).stroke(Theme.border.opacity(0.6), lineWidth: 0.5))
    }

    private func badge(_ text: String, color: Color) -> some View {
        Text(text)
            .font(.caption2.weight(.semibold))
            .foregroundStyle(color)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(color.opacity(0.15))
            .clipShape(Capsule())
    }
}

// MARK: - Mods

struct TierBadge: View {
    let tier: Int

    var body: some View {
        let color = tierColor(tier)
        Text("T\(tier)")
            .font(.system(size: 10, weight: .bold))
            .foregroundStyle(color)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(color.opacity(0.15))
            .clipShape(Capsule())
    }
}

/// One toggleable modifier row with gold numbers and an optional tier badge.
struct ModRowView: View {
    let mod: ParsedItem.Mod
    let type: ModType
    let isEnabled: Bool
    let onToggle: () -> Void

    var body: some View {
        Button(action: onToggle) {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: isEnabled ? "checkmark.square.fill" : "square")
                    .font(.system(size: 14))
                    .foregroundStyle(isEnabled ? Theme.accent : Theme.textMuted)
                    .padding(.top, 1)

                VStack(alignment: .leading, spacing: 2) {
                    if type != .explicit {
                        Text(type.displayName.uppercased())
                            .font(.system(size: 9, weight: .semibold))
                            .foregroundStyle(Theme.textMuted)
                    }
                    Text(highlightedModText(mod.text))
                        .font(.callout)
                        .foregroundStyle(isEnabled ? Theme.textPrimary : Theme.textMuted)
                        .multilineTextAlignment(.leading)
                        .fixedSize(horizontal: false, vertical: true)
                }

                Spacer(minLength: 4)

                if let tier = mod.tier {
                    TierBadge(tier: tier)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(isEnabled ? Theme.surface : Theme.surface.opacity(0.45))
            .overlay(alignment: .bottom) {
                Rectangle()
                    .fill(Theme.border.opacity(0.6))
                    .frame(height: 1)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

/// Modifier list with Select All / Deselect All and per-mod checkboxes.
struct ModsListView: View {
    let item: ParsedItem
    let enabledIndices: Set<Int>
    let onToggle: (Int) -> Void
    let onSetAll: (Bool) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Text("Modifiers")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Theme.textPrimary)
                Text("\(enabledIndices.count)/\(item.allMods.count)")
                    .font(.caption2)
                    .foregroundStyle(Theme.textMuted)
                Spacer()
                Button("Select All") { onSetAll(true) }
                    .buttonStyle(.plain)
                    .font(.caption)
                    .foregroundStyle(Theme.accent)
                Text("·")
                    .font(.caption)
                    .foregroundStyle(Theme.textMuted)
                Button("Deselect All") { onSetAll(false) }
                    .buttonStyle(.plain)
                    .font(.caption)
                    .foregroundStyle(Theme.accent)
            }

            VStack(spacing: 0) {
                ForEach(Array(item.typedMods.enumerated()), id: \.offset) { index, entry in
                    ModRowView(
                        mod: entry.mod,
                        type: entry.type,
                        isEnabled: enabledIndices.contains(index)
                    ) {
                        onToggle(index)
                    }
                }
            }
            .background(Theme.surface)
            .clipShape(RoundedRectangle(cornerRadius: 8))
            .overlay(
                RoundedRectangle(cornerRadius: 8)
                    .stroke(Theme.border, lineWidth: 1)
            )
        }
    }
}

/// Read-only modifier list in the same visual language as `ModsListView`.
struct ModsReadOnlyView: View {
    let item: ParsedItem

    var body: some View {
        let mods = item.typedMods
        if !mods.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                Text("Modifiers (\(mods.count))")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Theme.textPrimary)

                VStack(spacing: 0) {
                    ForEach(Array(mods.enumerated()), id: \.offset) { _, entry in
                        HStack(alignment: .top, spacing: 10) {
                            Image(systemName: "diamond.fill")
                                .font(.system(size: 7))
                                .foregroundStyle(Theme.textMuted)
                                .padding(.top, 5)

                            VStack(alignment: .leading, spacing: 2) {
                                if entry.type != .explicit {
                                    Text(entry.type.displayName.uppercased())
                                        .font(.system(size: 9, weight: .semibold))
                                        .foregroundStyle(Theme.textMuted)
                                }
                                Text(highlightedModText(entry.mod.text))
                                    .font(.callout)
                                    .foregroundStyle(Theme.textPrimary)
                                    .multilineTextAlignment(.leading)
                                    .fixedSize(horizontal: false, vertical: true)
                            }

                            Spacer(minLength: 4)

                            if let tier = entry.mod.tier {
                                TierBadge(tier: tier)
                            }
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 8)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .overlay(alignment: .bottom) {
                            Rectangle()
                                .fill(Theme.border.opacity(0.6))
                                .frame(height: 1)
                        }
                    }
                }
                .background(Theme.surface)
                .clipShape(RoundedRectangle(cornerRadius: 8))
                .overlay(
                    RoundedRectangle(cornerRadius: 8)
                        .stroke(Theme.border, lineWidth: 1)
                )
            }
        }
    }
}

// MARK: - Accessibility guide

/// Explains why auto-copy needs Accessibility and how to grant it.
struct AccessibilityGuideView: View {
    var compact: Bool = false
    let onOpenSettings: () -> Void
    let onRecheck: (() -> Void)?

    var body: some View {
        if compact {
            HStack(alignment: .center, spacing: 10) {
                Image(systemName: "lock.shield.fill")
                    .foregroundStyle(Theme.corrupted)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Accessibility permission needed")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Theme.textPrimary)
                    Text("Auto-copy cannot send Control+Option+Command+C without it. Enable Poe2Holder in System Settings → Privacy & Security → Accessibility.")
                        .font(.caption2)
                        .foregroundStyle(Theme.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 8)
                Button("Open Settings", action: onOpenSettings)
                    .buttonStyle(.borderedProminent)
                    .tint(Theme.accent)
                    .controlSize(.small)
                if let onRecheck {
                    Button("Re-check", action: onRecheck)
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                }
            }
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.corrupted.opacity(0.10))
            .clipShape(RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(Theme.corrupted.opacity(0.4), lineWidth: 1))
        } else {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    Image(systemName: "lock.shield.fill")
                        .font(.title2)
                        .foregroundStyle(Theme.corrupted)
                    Text("Accessibility permission needed")
                        .font(.headline)
                        .foregroundStyle(Theme.textPrimary)
                }

                Text("Auto-copy needs Accessibility permission so Poe2Holder can send Control+Option+Command+C to the game. Without it, the price-check hotkey cannot copy the item under your cursor.")
                    .font(.caption)
                    .foregroundStyle(Theme.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)

                VStack(alignment: .leading, spacing: 4) {
                    Text("1. Click Open Accessibility Settings")
                    Text("2. Enable Poe2Holder in the Accessibility list")
                    Text("3. Come back and click Re-check, then press the hotkey again")
                }
                .font(.caption)
                .foregroundStyle(Theme.textPrimary)

                HStack(spacing: 8) {
                    Button("Open Accessibility Settings", action: onOpenSettings)
                        .buttonStyle(.borderedProminent)
                        .tint(Theme.accent)
                        .font(.caption)
                    if let onRecheck {
                        Button("Re-check", action: onRecheck)
                            .buttonStyle(.bordered)
                            .font(.caption)
                    }
                }
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.corrupted.opacity(0.10))
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(Theme.corrupted.opacity(0.4), lineWidth: 1))
        }
    }
}

// MARK: - Results

/// Median price, cheapest listings and trade actions for a price summary.
struct PriceSummaryView: View {
    let summary: PriceSummary
    var compact: Bool = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(spacing: 4) {
                if let median = summary.medianPrice {
                    HStack(alignment: .firstTextBaseline, spacing: 4) {
                        Text(formatPrice(median))
                            .font(.system(compact ? .title : .largeTitle, design: .rounded).weight(.bold))
                            .foregroundStyle(Theme.accent)
                        Text(summary.currencyLabel)
                            .font(.caption)
                            .foregroundStyle(Theme.accentDim)
                    }
                    Text("Median Price")
                        .font(.caption2)
                        .foregroundStyle(Theme.textSecondary)
                } else if let cheapest = summary.results.first(where: {
                    $0.listing.listing.price?.amount != nil && $0.listing.listing.price?.currency != nil
                }) {
                    Text(cheapest.listing.displayPrice)
                        .font(.system(compact ? .title : .largeTitle, design: .rounded).weight(.bold))
                        .foregroundStyle(Theme.accent)
                    Text("Cheapest")
                        .font(.caption2)
                        .foregroundStyle(Theme.textSecondary)
                } else if summary.results.isEmpty {
                    Text(summary.totalListings == 0 ? "No listings found" : "No priced listings")
                        .foregroundStyle(Theme.textSecondary)
                } else {
                    Text("No priced listings")
                        .foregroundStyle(Theme.textSecondary)
                }

                if let min = summary.minPrice, let max = summary.maxPrice {
                    Text("\(formatPrice(min)) – \(formatPrice(max)) \(summary.currencyLabel)")
                        .font(.caption)
                        .foregroundStyle(Theme.textSecondary)
                }

                HStack(spacing: 6) {
                    Text("\(summary.totalListings) listings")
                    if summary.matchedMods > 0 {
                        Text("· \(summary.matchedMods) mods")
                    }
                    if summary.queryMode == .relaxed {
                        Text("· Relaxed")
                            .foregroundStyle(Theme.chaos)
                    }
                    if summary.totalListings > 0 && summary.totalListings < 3 {
                        Text("· Low sample")
                            .foregroundStyle(Theme.chaos)
                    }
                }
                .font(.caption2)
                .foregroundStyle(Theme.textMuted)
            }
            .frame(maxWidth: .infinity)
            .padding(12)
            .background(Theme.surface)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(
                RoundedRectangle(cornerRadius: 10)
                    .stroke(Theme.accent.opacity(0.3), lineWidth: 1)
            )

            HStack(spacing: 8) {
                Button {
                    openInTrade(league: summary.league, searchId: summary.searchId)
                } label: {
                    Label("Open in Trade", systemImage: "safari")
                        .font(.caption)
                }
                .buttonStyle(.bordered)
                .tint(Theme.accent)
            }

            if !summary.results.isEmpty {
                Text("Cheapest Listings")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Theme.textPrimary)

                ForEach(Array(summary.results.prefix(compact ? 5 : 10))) { result in
                    listingRow(result)
                }
            }
        }
    }

    private func listingRow(_ result: PricedResult) -> some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text(result.listing.item.name ?? result.listing.item.typeLine ?? "Unknown")
                    .font(.caption)
                    .foregroundStyle(Theme.textPrimary)
                    .lineLimit(1)
                if let seller = result.listing.listing.account?.lastCharacterName {
                    Text(seller)
                        .font(.caption2)
                        .foregroundStyle(Theme.textMuted)
                }
            }
            Spacer()
            VStack(alignment: .trailing, spacing: 2) {
                Text(result.listing.displayPrice)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(Theme.accent)
                if let chaos = result.chaosValue {
                    Text("\(formatPrice(chaos))c")
                        .font(.caption2)
                        .foregroundStyle(Theme.textMuted)
                }
            }
        }
        .padding(8)
        .background(Theme.surface)
        .clipShape(RoundedRectangle(cornerRadius: 6))
    }

    private func openInTrade(league: String, searchId: String?) {
        let unreserved = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")
        let leagueEncoded = league.addingPercentEncoding(withAllowedCharacters: unreserved) ?? league
        var urlString = "https://www.pathofexile.com/trade2/search/poe2/\(leagueEncoded)"
        if let searchId, !searchId.isEmpty,
           let encoded = searchId.addingPercentEncoding(withAllowedCharacters: unreserved) {
            urlString += "/\(encoded)"
        }
        if let url = URL(string: urlString) {
            NSWorkspace.shared.open(url)
        }
    }
}

// MARK: - League picker

/// Menu picker for the trade league, always including the current selection.
struct LeaguePicker: View {
    let league: String
    let leagues: [String]
    let onSelect: (String) -> Void

    var body: some View {
        Picker("League", selection: Binding(get: { league }, set: { onSelect($0) })) {
            ForEach(options, id: \.self) { name in
                Text(name).tag(name)
            }
        }
        .labelsHidden()
        .pickerStyle(.menu)
        .controlSize(.small)
        .fixedSize()
    }

    private var options: [String] {
        var list = leagues
        if !list.contains(league) {
            list.insert(league, at: 0)
        }
        return list.isEmpty ? [league] : list
    }
}
