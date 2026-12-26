import SwiftUI
import AppKit
import CoreText

@main
struct Poe2HolderApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) var appDelegate
    @State private var appModel = AppModel()

    var body: some Scene {
        Window("Poe2Holder", id: "main") {
            ZStack {
                Group {
                    if !appModel.isSetupComplete {
                        OnboardingView()
                    } else {
                        ContentView()
                    }
                }

                WindowConfigurator()
                    .allowsHitTesting(false)
            }
            .background(Theme.abyss)
            .environment(appModel)
            .environment(\.priceEstimator, appDelegate.priceEstimator)
            .environment(\.tradeClient, appDelegate.tradeClient)
            .environment(\.craftPlanner, appDelegate.craftPlanner)
            .preferredColorScheme(.dark)
            .tint(Theme.accent)
            .task {
                let store = DataStore.shared
                if store.isSetupComplete {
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
        .windowResizability(.contentMinSize)
        .defaultSize(width: 440, height: 700)
        .commands {
            CommandGroup(replacing: .appSettings) {
                Button("Settings…") {
                    appDelegate.showSettings()
                }
                .keyboardShortcut(",", modifiers: .command)
            }
        }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    let cache: CacheStore
    let tradeClient: TradeClient
    let scoutClient: Poe2ScoutClient
    let craftPlanner: CraftPlanner
    let modMatcher: ModMatcher
    let priceEstimator: PriceEstimator

    weak var appModel: AppModel?

    private let hotkeyManager = HotkeyManager()
    private var floatingPanelManager: FloatingPanelManager?
    private var searchGeneration = 0
    private var statusItem: NSStatusItem?

    override init() {
        let cache = CacheStore()
        let tradeClient = TradeClient(cache: cache)
        let scoutClient = Poe2ScoutClient(cache: cache)
        let modMatcher = ModMatcher()
        self.cache = cache
        self.tradeClient = tradeClient
        self.scoutClient = scoutClient
        self.craftPlanner = CraftPlanner(scoutClient: scoutClient, cache: cache)
        self.modMatcher = modMatcher
        self.priceEstimator = PriceEstimator(
            tradeClient: tradeClient,
            scoutClient: scoutClient,
            cache: cache,
            modMatcher: modMatcher
        )
        // Register fonts before any view body runs, so first-use font probes see them.
        Self.registerBundledFonts()
        super.init()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.appearance = NSAppearance(named: .darkAqua)
        NSApp.setActivationPolicy(.regular)
        Logger.log("App started")

        let statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        statusItem.button?.title = "P2H"
        let menu = NSMenu()
        let showItem = NSMenuItem(title: "Show Window", action: #selector(showMainWindow), keyEquivalent: "")
        showItem.target = self
        menu.addItem(showItem)
        let settingsItem = NSMenuItem(title: "Settings...", action: #selector(showSettings), keyEquivalent: ",")
        settingsItem.target = self
        menu.addItem(settingsItem)
        menu.addItem(.separator())
        menu.addItem(NSMenuItem(title: "Quit", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q"))
        statusItem.menu = menu
        self.statusItem = statusItem

        AutoCopy.startTracking()
        if DataStore.shared.autoCopyEnabled, !AutoCopy.accessibilityTrusted() {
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

    private static func registerBundledFonts() {
        let urls = Bundle.main.urls(forResourcesWithExtension: "ttf", subdirectory: nil) ?? []
        guard !urls.isEmpty else {
            Logger.log("No bundled fonts found")
            return
        }
        let registered = urls.filter { CTFontManagerRegisterFontsForURL($0 as CFURL, .process, nil) }.count
        Logger.log("Registered \(registered) bundled fonts")
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    func applicationWillTerminate(_ notification: Notification) {
        hotkeyManager.unregister()
        if let statusItem { NSStatusBar.system.removeStatusItem(statusItem) }
        Logger.log("App terminated")
    }

    @objc private func showMainWindow() {
        NSApp.activate(ignoringOtherApps: true)
        for window in NSApp.windows
        where window.title.contains("Poe2Holder") || window.identifier?.rawValue == "main" {
            window.makeKeyAndOrderFront(nil)
        }
    }

    @objc func showSettings() {
        appModel?.showsSettings = true
        appModel?.settingsSection = .game
        showMainWindow()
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
        if DataStore.shared.autoCopyEnabled {
            guard ensureAccessibilityOrShowGuide() else { return }
            let outcome = await AutoCopy.sendAdvancedCopy()
            guard outcome.trusted else {
                panelManager().showAccessibilityGuide()
                return
            }
            await priceCheckFromClipboard(keepToggledMods: keepToggledMods, autoCopy: outcome)
        } else {
            Logger.log("Auto-copy disabled; reading clipboard directly")
            let outcome = AutoCopyOutcome(trusted: false, beforeChangeCount: nil, didChange: false, targetName: nil)
            await priceCheckFromClipboard(keepToggledMods: keepToggledMods, autoCopy: outcome)
        }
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
        if DataStore.shared.autoCopyEnabled {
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
            showQuickTradePanel(for: item)
        } else {
            Logger.log("Auto-copy disabled; reading clipboard directly (Quick trade)")
            switch parseCurrentClipboard(context: "Quick trade") {
            case .item(let item):
                showQuickTradePanel(for: item)
            case .failure(let message):
                panelManager().showError(message)
            }
        }
    }

    /// Shared tail for the quick-trade hotkey: log and open the panel.
    private func showQuickTradePanel(for item: ParsedItem) {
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
