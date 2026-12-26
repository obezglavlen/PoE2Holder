import Foundation
import Observation

@MainActor
@Observable
final class AppModel {
    var selectedTab: Tab = .priceCheck
    var gamePath: String?
    var logPath: String?
    var currentLeague: String = "Standard"
    var isOnlineOnly: Bool = false
    var discoveredBottlePath: String?
    var isSetupComplete: Bool = false

    var hotkey: HotkeySettings = .default
    var quickTradeHotkey: HotkeySettings = .quickTrade
    var repasteHotkey: HotkeySettings = .repaste

    /// League names fetched from the trade API.
    var leagues: [String] = []
    /// Leagues currently offered for selection (kept in sync with `leagues`).
    var selectedLeagues: [String] = []

    /// Called after a hotkey changes in Settings so the AppDelegate can re-register.
    @ObservationIgnored var onHotkeysChanged: (() -> Void)?
    @ObservationIgnored var cacheStore: CacheStore?

    enum Tab: String, CaseIterable {
        case priceCheck = "Price Check"
        case itemInfo = "Item Info"
        case waystones = "Waystones"
        case trade = "Trade"
        case craft = "Craft"

        var icon: String {
            switch self {
            case .priceCheck: "tag"
            case .itemInfo: "info.circle"
            case .waystones: "diamond"
            case .trade: "arrow.triangle.swap"
            case .craft: "hammer"
            }
        }
    }

    /// Fetch league names from the trade API and update the pickers.
    func refreshLeagues(using tradeClient: TradeClient) async {
        do {
            let infos = try await tradeClient.getLeagues()
            let ids = infos.map(\.id)
            Logger.log("Leagues fetched: \(ids.joined(separator: ", "))")
            applyLeagues(ids)
        } catch {
            Logger.log("League fetch failed: \(error.localizedDescription)")
            if leagues.isEmpty {
                applyLeagues(["Standard", "Hardcore"])
            }
        }
    }

    func applyLeagues(_ ids: [String]) {
        var list = ids.isEmpty ? ["Standard", "Hardcore"] : ids
        if !list.contains(currentLeague) {
            list.insert(currentLeague, at: 0)
        }
        leagues = list
        selectedLeagues = list
    }
}

struct HotkeySettings: Codable, Equatable {
    var key: String = "d"
    var modifiers: Int = 1_048_576 | 524_288 // option + control

    static let `default` = HotkeySettings()
    static let quickTrade = HotkeySettings(key: "s", modifiers: 1_048_576 | 524_288)
    static let repaste = HotkeySettings(key: "r", modifiers: 1_048_576 | 524_288)

    var displayString: String {
        var parts: [String] = []
        if modifiers & 1_048_576 != 0 { parts.append("⌥") }
        if modifiers & 524_288 != 0 { parts.append("⌃") }
        if modifiers & 262_144 != 0 { parts.append("⌘") }
        if modifiers & 131_072 != 0 { parts.append("⇧") }
        parts.append(key.uppercased())
        return parts.joined()
    }
}
