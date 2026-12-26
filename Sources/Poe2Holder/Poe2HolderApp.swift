import SwiftUI
import AppKit

@main
struct Poe2HolderApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) var appDelegate
    @State private var appModel = AppModel()

    var body: some Scene {
        Window("Poe2Holder", id: "main") {
            Group {
                if !appModel.isSetupComplete {
                    OnboardingView()
                        .frame(width: 500, height: 560)
                } else {
                    ContentView()
                }
            }
            .environment(appModel)
            .environment(\.priceEstimator, appDelegate.priceEstimator)
            .environment(\.tradeClient, appDelegate.tradeClient)
            .task {
                let store = DataStore.shared
                if store.isSetupComplete {
                    appModel.isSetupComplete = true
                    appModel.gamePath = store.gamePath
                    appModel.logPath = store.logPath
                }
                appModel.currentLeague = store.league
                appModel.hotkey = store.hotkey
                appModel.quickTradeHotkey = store.quickTradeHotkey
                appModel.repasteHotkey = store.repasteHotkey

                appDelegate.appModel = appModel
                appModel.cacheStore = appDelegate.cache
                let delegate = appDelegate
                appModel.onHotkeysChanged = { [weak delegate] in
                    delegate?.registerHotkeys()
                }

                await appModel.refreshLeagues(using: appDelegate.tradeClient)
            }
        }
        .windowStyle(.hiddenTitleBar)
        .windowResizability(.contentSize)
        .defaultSize(width: 440, height: 700)

        Settings {
            SettingsView()
                .environment(appModel)
        }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    let cache: CacheStore
    let tradeClient: TradeClient
    let scoutClient: Poe2ScoutClient
    let modMatcher: ModMatcher
    let priceEstimator: PriceEstimator

    weak var appModel: AppModel?

    private let hotkeyManager = HotkeyManager()
    private var floatingPanelManager: FloatingPanelManager?
    private var searchGeneration = 0

    override init() {
        let cache = CacheStore()
        let tradeClient = TradeClient(cache: cache)
        let scoutClient = Poe2ScoutClient(cache: cache)
        let modMatcher = ModMatcher()
        self.cache = cache
        self.tradeClient = tradeClient
        self.scoutClient = scoutClient
        self.modMatcher = modMatcher
        self.priceEstimator = PriceEstimator(
            tradeClient: tradeClient,
            scoutClient: scoutClient,
            cache: cache,
            modMatcher: modMatcher
        )
        super.init()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
        Logger.log("App started")

        AutoCopy.startTracking()
        if !AutoCopy.accessibilityTrusted() {
            Logger.log("Accessibility not trusted at launch; prompting")
            AutoCopy.requestAccessibility()
        }

        hotkeyManager.onTrigger = { [weak self] action in
            self?.handleHotkey(action)
        }
        registerHotkeys()

        let manager = FloatingPanelManager()
        manager.onSearch = { [weak self] item, indices, league in
            guard let self, let manager = self.floatingPanelManager else { return }
            self.search(
                item: item,
                selectedModIndices: indices,
                league: league,
                baseStats: manager.baseStats,
                manager: manager
            )
        }
        manager.onRepaste = { [weak self] in
            self?.handleHotkey(.repasteCheck)
        }
        manager.onLeagueChange = { [weak self] league in
            self?.appModel?.currentLeague = league
        }
        floatingPanelManager = manager

        // Preload trade stats so mod matching works on the first search.
        let tradeClient = self.tradeClient
        let modMatcher = self.modMatcher
        Task {
            do {
                let stats = try await tradeClient.getStats()
                await modMatcher.loadStats(stats)
                Logger.log("Trade stats loaded: \(stats.count) entries")
            } catch {
                Logger.log("Trade stats load failed: \(error.localizedDescription)")
            }
        }

        // Warm the league list cache for the floating panel.
        Task { [weak self] in
            do {
                let leagues = try await tradeClient.getLeagues()
                let ids = leagues.map(\.id)
                Logger.log("Leagues fetched: \(ids.joined(separator: ", "))")
                self?.floatingPanelManager?.leagues = ids
            } catch {
                Logger.log("League fetch failed: \(error.localizedDescription)")
            }
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    func applicationWillTerminate(_ notification: Notification) {
        hotkeyManager.unregister()
        Logger.log("App terminated")
    }

    /// Re-register hotkeys from persisted settings.
    func registerHotkeys() {
        let store = DataStore.shared
        hotkeyManager.hotkeys = [
            .priceCheck: store.hotkey,
            .quickTrade: store.quickTradeHotkey,
            .repasteCheck: store.repasteHotkey,
        ]
        hotkeyManager.register()
        Logger.log("Hotkeys registered: \(hotkeyManager.isEnabled ? "ok" : "failed")")
    }

    // MARK: - Hotkey handling

    private func handleHotkey(_ action: HotkeyAction) {
        switch action {
        case .priceCheck:
            Task { await sendCopyAndCheck(keepToggledMods: false) }
        case .quickTrade:
            Task { await openPanelForClipboard() }
        case .repasteCheck:
            Task { await sendCopyAndCheck(keepToggledMods: true) }
        }
    }

    private enum ClipboardReadResult {
        case item(ParsedItem)
        case failure(String)
    }

    /// Show the Accessibility permission guide when auto-copy cannot run.
    private func ensureAccessibilityOrShowGuide() -> Bool {
        guard AutoCopy.accessibilityTrusted() else {
            Logger.log("Hotkey: Accessibility permission not granted; showing guide")
            AutoCopy.requestAccessibility()
            panelManager().showAccessibilityGuide()
            return false
        }
        return true
    }

    /// Send the in-game advanced copy key combo, then read the clipboard and search.
    private func sendCopyAndCheck(keepToggledMods: Bool) async {
        guard ensureAccessibilityOrShowGuide() else { return }
        let outcome = await AutoCopy.sendAdvancedCopy()
        guard outcome.trusted else {
            panelManager().showAccessibilityGuide()
            return
        }
        await priceCheckFromClipboard(keepToggledMods: keepToggledMods, autoCopy: outcome)
    }

    /// Read the clipboard after an auto-copy attempt. Without Accessibility permission we fall back
    /// to the clipboard as-is; otherwise wait for the pasteboard to actually change so a stale item is never re-priced.
    private func readItem(after outcome: AutoCopyOutcome, context: String) async -> ClipboardReadResult {
        guard outcome.trusted else {
            Logger.log("\(context): auto-copy unavailable (not trusted); reading current clipboard")
            return parseCurrentClipboard(context: context)
        }
        guard let before = outcome.beforeChangeCount else {
            return .failure("Could not read the clipboard before auto-copy. Try again.")
        }

        if !outcome.didChange {
            var changed = false
            for _ in 0..<44 { // ~2.2s
                if NSPasteboard.general.changeCount != before {
                    changed = true
                    break
                }
                try? await Task.sleep(nanoseconds: 50_000_000)
            }

            if !changed {
                let after = NSPasteboard.general.changeCount
                Logger.log("\(context): auto-copy did not change clipboard (before=\(before), after=\(after), target=\(outcome.targetName ?? "unknown"))")
                return .failure("Auto-copy did not reach the game. Grant Accessibility permission and keep the game focused, then try again — or copy the item manually and press Paste.")
            }
        }

        // The pasteboard can change before the item text is fully written; retry the parse briefly.
        for attempt in 0..<20 {
            if let text = NSPasteboard.general.string(forType: .string), !text.isEmpty {
                if let item = ItemParser.parse(text) { return .item(item) }
                if attempt == 0 {
                    Logger.log("Item parse failed (\(text.count) chars); retrying (clipboard sync). First 200 chars: \(String(text.prefix(200)))")
                }
            }
            try? await Task.sleep(nanoseconds: 50_000_000)
        }
        Logger.log("\(context): item parse failed after auto-copy (clipboard did change)")
        return parseCurrentClipboard(context: context)
    }

    private func parseCurrentClipboard(context: String) -> ClipboardReadResult {
        let text = NSPasteboard.general.string(forType: .string)
        if text == nil || text?.isEmpty == true {
            Logger.log("\(context): clipboard empty")
            return .failure("Clipboard is empty. Copy an item in-game first.")
        }
        if let text, let item = ItemParser.parse(text) {
            return .item(item)
        }
        Logger.log("\(context): item parse failed")
        return .failure("Clipboard does not contain a valid PoE2 item.")
    }

    /// Read the clipboard, parse the item, open the panel and search.
    /// `keepToggledMods` reuses the panel's current mod selection when the item is unchanged.
    private func priceCheckFromClipboard(keepToggledMods: Bool, autoCopy outcome: AutoCopyOutcome) async {
        let item: ParsedItem
        switch await readItem(after: outcome, context: "Hotkey") {
        case .item(let parsed):
            item = parsed
        case .failure(let message):
            panelManager().showError(message)
            return
        }
        Logger.log("Parsed item: \(item.rarity.rawValue) \(item.name) (\(item.baseType)), mods: \(item.allMods.count)")

        let manager = panelManager()
        let league = appModel?.currentLeague ?? DataStore.shared.league
        let keptMods: Set<Int>? = (keepToggledMods && manager.currentItem == item) ? manager.enabledModIndices : nil

        manager.showPriceCheck(item: item, isLoading: true, enabledMods: keptMods)
        manager.league = league
        search(
            item: item,
            selectedModIndices: keptMods,
            league: league,
            baseStats: manager.baseStats,
            manager: manager
        )
    }

    /// Open the floating panel for the clipboard item without searching.
    private func openPanelForClipboard() async {
        searchGeneration += 1
        guard ensureAccessibilityOrShowGuide() else { return }
        let outcome = await AutoCopy.sendAdvancedCopy()
        guard outcome.trusted else {
            panelManager().showAccessibilityGuide()
            return
        }
        let item: ParsedItem
        switch await readItem(after: outcome, context: "Quick trade") {
        case .item(let parsed):
            item = parsed
        case .failure(let message):
            panelManager().showError(message)
            return
        }
        Logger.log("Quick trade panel: \(item.rarity.rawValue) \(item.name), mods: \(item.allMods.count)")
        let manager = panelManager()
        manager.showPriceCheck(item: item, isLoading: false)
        manager.league = appModel?.currentLeague ?? DataStore.shared.league
    }

    private func search(
        item: ParsedItem,
        selectedModIndices: Set<Int>?,
        league: String,
        baseStats: BaseStatFilters,
        manager: FloatingPanelManager
    ) {
        let selection = selectedModIndices.map { $0.sorted().description } ?? "all"
        Logger.log("Search query: \(item.name) league=\(league) mods=\(selection) baseStats=\(baseStats.cacheDescriptor)")
        searchGeneration += 1
        let generation = searchGeneration
        Task {
            do {
                let summary = try await priceEstimator.estimateWithMods(
                    from: item,
                    league: league,
                    selectedModIndices: selectedModIndices,
                    baseStats: baseStats
                )
                let median = summary.medianPrice.map { String(format: "%.1f", $0) } ?? "n/a"
                Logger.log("Search results: \(summary.totalListings) listings, median=\(median)")
                guard generation == searchGeneration, manager.currentItem == item else { return }
                manager.update(summary: summary)
            } catch {
                Logger.log("Search failed: \(error.localizedDescription)")
                guard generation == searchGeneration, manager.currentItem == item else { return }
                manager.showError(error.localizedDescription)
            }
        }
    }

    private func panelManager() -> FloatingPanelManager {
        let manager = floatingPanelManager ?? FloatingPanelManager()
        floatingPanelManager = manager
        if let leagues = appModel?.leagues, !leagues.isEmpty {
            manager.leagues = leagues
        }
        return manager
    }
}
