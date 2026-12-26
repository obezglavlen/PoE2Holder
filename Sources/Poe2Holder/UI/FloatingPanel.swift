import SwiftUI
import AppKit

/// A floating, non-activating panel that sits above the game.
@MainActor
final class FloatingPanelController<Content: View>: NSObject, NSWindowDelegate {
    private var panel: NSPanel?

    func show(content: Content, size: CGSize = CGSize(width: 380, height: 580)) {
        if panel == nil {
            let contentView = NSHostingView(rootView: content)
            contentView.frame = NSRect(origin: .zero, size: size)

            panel = NSPanel(
                contentRect: NSRect(origin: .zero, size: size),
                styleMask: [.nonactivatingPanel, .titled, .closable, .resizable, .fullSizeContentView],
                backing: .buffered,
                defer: false
            )

            panel?.contentView = contentView
            panel?.isFloatingPanel = true
            panel?.level = .floating
            panel?.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]
            panel?.titlebarAppearsTransparent = true
            panel?.titleVisibility = .hidden
            panel?.standardWindowButton(.miniaturizeButton)?.isHidden = true
            panel?.standardWindowButton(.zoomButton)?.isHidden = true
            panel?.isReleasedWhenClosed = false
            panel?.delegate = self
            panel?.hidesOnDeactivate = false
            panel?.becomesKeyOnlyIfNeeded = true
            panel?.backgroundColor = NSColor(red: 0.05, green: 0.05, blue: 0.06, alpha: 0.95)

            // Center on screen
            if let screen = NSScreen.main {
                let screenRect = screen.visibleFrame
                let origin = NSPoint(
                    x: screenRect.maxX - size.width - 40,
                    y: screenRect.midY - size.height / 2
                )
                panel?.setFrameOrigin(origin)
            }
        } else {
            // Re-showing an existing panel must pick up the new content.
            (panel?.contentView as? NSHostingView<Content>)?.rootView = content
        }

        panel?.makeKeyAndOrderFront(nil)
    }

    func hide() {
        panel?.orderOut(nil)
    }

    func close() {
        panel?.close()
        panel = nil
    }

    func windowWillClose(_ notification: Notification) {
        panel = nil
    }
}

/// Observable bridge for the floating panel so it can be shown/hidden from anywhere.
@MainActor
@Observable
final class FloatingPanelManager {
    var isShowing = false
    var currentItem: ParsedItem?
    var currentSummary: PriceSummary?
    var isLoading = false
    var errorMessage: String?
    var needsAccessibilityPermission = false
    var enabledModIndices: Set<Int> = []
    var baseStatFilters: [BaseStatFilter] = BaseStatFilter.hydrated(from: nil)
    var league: String = "Standard"
    var leagues: [String] = []

    /// User-edited base stat ranges ready for the estimator.
    var baseStats: BaseStatFilters { BaseStatFilters(filters: baseStatFilters) }

    var onSearch: ((ParsedItem, Set<Int>, String) -> Void)?
    var onRepaste: (() -> Void)?
    var onLeagueChange: ((String) -> Void)?

    private var pricePanel: FloatingPanelController<PriceCheckPanel>?

    func showPriceCheck(
        item: ParsedItem? = nil,
        summary: PriceSummary? = nil,
        isLoading: Bool = false,
        enabledMods: Set<Int>? = nil
    ) {
        if item != currentItem {
            baseStatFilters = BaseStatFilter.hydrated(from: item)
        }
        currentItem = item
        currentSummary = summary
        self.isLoading = isLoading
        errorMessage = nil
        needsAccessibilityPermission = false
        enabledModIndices = enabledMods ?? Set(item?.allMods.indices ?? 0..<0)
        league = DataStore.shared.league
        isShowing = true
        refresh()
    }

    func update(summary: PriceSummary) {
        currentSummary = summary
        isLoading = false
        errorMessage = nil
        if isShowing { refresh() }
    }

    func showError(_ message: String) {
        currentSummary = nil
        errorMessage = message
        isLoading = false
        needsAccessibilityPermission = false
        isShowing = true
        refresh()
    }

    /// Show the Accessibility permission guide instead of pricing a stale clipboard item.
    func showAccessibilityGuide() {
        currentItem = nil
        currentSummary = nil
        errorMessage = nil
        enabledModIndices = []
        baseStatFilters = BaseStatFilter.hydrated(from: nil)
        isLoading = false
        needsAccessibilityPermission = true
        isShowing = true
        refresh()
    }

    func recheckAccessibility() {
        if AutoCopy.accessibilityTrusted() {
            needsAccessibilityPermission = false
        }
        refresh()
    }

    func toggleMod(_ index: Int) {
        if enabledModIndices.contains(index) {
            enabledModIndices.remove(index)
        } else {
            enabledModIndices.insert(index)
        }
        refresh()
    }

    func setAllMods(_ enabled: Bool) {
        enabledModIndices = enabled ? Set(currentItem?.allMods.indices ?? 0..<0) : []
        refresh()
    }

    func setBaseStat(index: Int, min: String, max: String) {
        guard baseStatFilters.indices.contains(index) else { return }
        baseStatFilters[index].min = min
        baseStatFilters[index].max = max
        refresh()
    }

    func selectLeague(_ league: String) {
        self.league = league
        DataStore.shared.league = league
        onLeagueChange?(league)
        refresh()
    }

    func search() {
        guard let item = currentItem, !isLoading else { return }
        isLoading = true
        errorMessage = nil
        currentSummary = nil
        refresh()
        onSearch?(item, enabledModIndices, league)
    }

    func repaste() {
        onRepaste?()
    }

    func reset() {
        currentItem = nil
        currentSummary = nil
        errorMessage = nil
        enabledModIndices = []
        baseStatFilters = BaseStatFilter.hydrated(from: nil)
        isLoading = false
        needsAccessibilityPermission = false
    }

    func hide() {
        pricePanel?.hide()
        isShowing = false
        reset()
    }

    private func refresh() {
        let content = PriceCheckPanel(
            item: currentItem,
            summary: currentSummary,
            isLoading: isLoading,
            errorMessage: errorMessage,
            enabledModIndices: enabledModIndices,
            baseStatFilters: baseStatFilters,
            needsAccessibilityPermission: needsAccessibilityPermission,
            league: league,
            leagues: leagues,
            onToggleMod: { [weak self] index in self?.toggleMod(index) },
            onSetAllMods: { [weak self] enabled in self?.setAllMods(enabled) },
            onChangeBaseStat: { [weak self] index, min, max in
                self?.setBaseStat(index: index, min: min, max: max)
            },
            onOpenAccessibilitySettings: { AutoCopy.openAccessibilitySettings() },
            onRecheckAccessibility: { [weak self] in self?.recheckAccessibility() },
            onSelectLeague: { [weak self] league in self?.selectLeague(league) },
            onSearch: { [weak self] in self?.search() },
            onRepaste: { [weak self] in self?.repaste() },
            onClose: { [weak self] in self?.hide() }
        )

        if pricePanel == nil {
            pricePanel = FloatingPanelController()
        }
        pricePanel?.show(content: content)
    }
}

/// Floating panel content: item card, toggleable mods and results.
struct PriceCheckPanel: View {
    let item: ParsedItem?
    let summary: PriceSummary?
    let isLoading: Bool
    let errorMessage: String?
    let enabledModIndices: Set<Int>
    let baseStatFilters: [BaseStatFilter]
    let needsAccessibilityPermission: Bool
    let league: String
    let leagues: [String]
    let onToggleMod: (Int) -> Void
    let onSetAllMods: (Bool) -> Void
    let onChangeBaseStat: (Int, String, String) -> Void
    let onOpenAccessibilitySettings: () -> Void
    let onRecheckAccessibility: () -> Void
    let onSelectLeague: (String) -> Void
    let onSearch: () -> Void
    let onRepaste: () -> Void
    let onClose: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            header
            Divider().background(Theme.border)

            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if needsAccessibilityPermission {
                        AccessibilityGuideView(
                            compact: false,
                            onOpenSettings: onOpenAccessibilitySettings,
                            onRecheck: onRecheckAccessibility
                        )
                    }

                    if let item {
                        ItemCardView(item: item)

                        let baseIndices = relevantBaseStatIndices(for: item)
                        if !baseIndices.isEmpty {
                            BaseStatsEditorView(filters: baseStatFilters, indices: baseIndices, onChange: onChangeBaseStat)
                        }

                        if requiresModSelection(item), !item.allMods.isEmpty {
                            ModsListView(
                                item: item,
                                enabledIndices: enabledModIndices,
                                onToggle: onToggleMod,
                                onSetAll: onSetAllMods
                            )
                        }

                        searchButton(item)
                    }

                    if isLoading {
                        loadingView
                    } else if let error = errorMessage {
                        errorBanner(error)
                    } else if let summary {
                        PriceSummaryView(summary: summary, compact: true)
                    }

                    if item == nil && !isLoading && errorMessage == nil && !needsAccessibilityPermission {
                        emptyView
                    }
                }
                .padding(12)
            }
        }
        .frame(minWidth: 340, maxWidth: 420, minHeight: 240, maxHeight: 640)
        .background(Theme.background)
    }

    // MARK: - Header

    private var header: some View {
        HStack(spacing: 8) {
            Text("Price Check")
                .font(.headline)
                .foregroundStyle(Theme.accent)

            LeaguePicker(league: league, leagues: leagues, onSelect: onSelectLeague)

            Spacer()

            Button(action: onRepaste) {
                Label("Paste", systemImage: "doc.on.clipboard")
                    .font(.caption)
            }
            .buttonStyle(.bordered)
            .tint(Theme.accent)
            .controlSize(.small)

            Button(action: onClose) {
                Image(systemName: "xmark.circle.fill")
                    .foregroundStyle(Theme.textSecondary)
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .background(Theme.surfaceHigh)
    }

    // MARK: - Search

    private func searchButton(_ item: ParsedItem) -> some View {
        Button(action: onSearch) {
            HStack(spacing: 6) {
                if isLoading {
                    ProgressView()
                        .controlSize(.small)
                } else {
                    Image(systemName: "magnifyingglass")
                }
                Text(isLoading ? "Searching..." : "Search Trade")
            }
            .font(.callout.weight(.semibold))
            .frame(maxWidth: .infinity)
            .padding(.vertical, 5)
        }
        .buttonStyle(.borderedProminent)
        .tint(Theme.accent)
        .disabled(isLoading || !canSearch(item))
    }

    private func canSearch(_ item: ParsedItem) -> Bool {
        if requiresModSelection(item) {
            return !enabledModIndices.isEmpty
        }
        return true
    }

    // MARK: - States

    private var loadingView: some View {
        VStack(spacing: 12) {
            ProgressView()
                .scaleEffect(1.2)
                .tint(Theme.accent)
            Text("Searching trade...")
                .font(.caption)
                .foregroundStyle(Theme.textSecondary)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 24)
    }

    private func errorBanner(_ error: String) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(Theme.corrupted)
            Text(error)
                .font(.caption)
                .foregroundStyle(Theme.textPrimary)
                .multilineTextAlignment(.leading)
            Spacer(minLength: 0)
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.corrupted.opacity(0.12))
        .clipShape(RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .stroke(Theme.corrupted.opacity(0.35), lineWidth: 1)
        )
    }

    private var emptyView: some View {
        VStack(spacing: 12) {
            Image(systemName: "tag")
                .font(.largeTitle)
                .foregroundStyle(Theme.textMuted)
            Text("Copy an item in-game, then press Paste")
                .font(.caption)
                .foregroundStyle(Theme.textSecondary)
                .multilineTextAlignment(.center)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 40)
    }
}
