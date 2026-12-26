import SwiftUI
import AppKit

struct ContentView: View {
    @Environment(AppModel.self) private var appModel
    @State private var accessibilityGranted = AutoCopy.accessibilityTrusted()

    var body: some View {
        @Bindable var appModel = appModel
        VStack(spacing: 0) {
            AppHeader()

            ZStack {
                // Always mounted so tab @State survives Settings visits.
                VStack(spacing: 0) {
                    if DataStore.shared.autoCopyEnabled && !accessibilityGranted {
                        AccessibilityGuideView(
                            compact: true,
                            onOpenSettings: { AutoCopy.openAccessibilitySettings() },
                            onRecheck: { refreshAccessibility() }
                        )
                        .padding(.horizontal, 10)
                        .padding(.top, 10)
                    }

                    PoTabs(
                        tabs: AppModel.Tab.allCases,
                        title: { $0.rawValue.uppercased() },
                        selection: $appModel.selectedTab
                    )

                    ZStack {
                        PriceCheckView().tabPage(isActive: appModel.selectedTab == .priceCheck)
                        ItemInfoView().tabPage(isActive: appModel.selectedTab == .itemInfo)
                        WaystonesView().tabPage(isActive: appModel.selectedTab == .waystones)
                        TradeView().tabPage(isActive: appModel.selectedTab == .trade)
                        CraftView().tabPage(isActive: appModel.selectedTab == .craft)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .animation(.easeOut(duration: 0.12), value: appModel.selectedTab)
                }
                .opacity(appModel.showsSettings ? 0 : 1)
                .allowsHitTesting(!appModel.showsSettings)
                .accessibilityHidden(appModel.showsSettings)

                VStack(spacing: 0) {
                    PoTabs(
                        tabs: AppModel.SettingsSection.allCases,
                        title: { $0.rawValue.uppercased() },
                        selection: $appModel.settingsSection,
                        height: 36
                    )
                    SettingsView()
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                .opacity(appModel.showsSettings ? 1 : 0)
                .allowsHitTesting(appModel.showsSettings)
                .accessibilityHidden(!appModel.showsSettings)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(Theme.background)
        .frame(minWidth: 440, minHeight: 700)
        .onAppear { refreshAccessibility() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            refreshAccessibility()
        }
    }

    private func refreshAccessibility() {
        accessibilityGranted = AutoCopy.accessibilityTrusted()
    }
}

/// Keeps a tab view alive (preserving its `@State`) while hiding and crossfading it.
private struct TabPageModifier: ViewModifier {
    let isActive: Bool

    func body(content: Content) -> some View {
        content
            .opacity(isActive ? 1 : 0)
            .allowsHitTesting(isActive)
            .accessibilityHidden(!isActive)
    }
}

private extension View {
    func tabPage(isActive: Bool) -> some View {
        modifier(TabPageModifier(isActive: isActive))
    }
}

// MARK: - App header

/// Custom 32pt title bar: brand mark on the left, Settings + window glyphs on the right.
struct AppHeader: View {
    @Environment(AppModel.self) private var appModel

    var body: some View {
        HStack(spacing: 0) {
            PoDiamond()
                .fill(Theme.accent)
                .frame(width: 4, height: 4)
            Text("POE2HOLDER")
                .font(PoFont.serif(12, .bold))
                .tracking(2.2)
                .foregroundStyle(Theme.accent)
                .padding(.leading, 7)

            Spacer(minLength: 0)

            HeaderButton(idleColor: Theme.textSecondary, hoverColor: Theme.textPrimary) {
                appModel.showsSettings.toggle()
            } label: { color in
                Text(appModel.showsSettings ? "Done" : "Settings")
                    .font(PoFont.sans(11.5, .medium))
                    .foregroundStyle(color)
                    .padding(.horizontal, 8)
            }
            .help(appModel.showsSettings ? "Close settings" : "Settings")

            Rectangle()
                .fill(Theme.borderSubtle)
                .frame(width: 1, height: 10)

            HeaderButton(idleColor: Theme.textMuted, hoverColor: Theme.textPrimary) {
                NSApp.keyWindow?.miniaturize(nil)
            } label: { color in
                Rectangle()
                    .fill(color)
                    .frame(width: 10, height: 1.5)
            }
            .accessibilityLabel("Minimise window")
            .help("Minimise")

            HeaderButton(idleColor: Theme.textMuted, hoverColor: Theme.textPrimary) {
                NSApp.keyWindow?.performClose(nil)
            } label: { color in
                CloseGlyph()
                    .stroke(color, lineWidth: 1)
                    .frame(width: 9, height: 9)
            }
            .accessibilityLabel("Close window")
            .help("Close")
        }
        .padding(.leading, 12)
        .padding(.trailing, 4)
        .frame(height: 32)
        .background(Theme.abyss)
    }
}

private struct HeaderButton<Label: View>: View {
    let idleColor: Color
    let hoverColor: Color
    let action: () -> Void
    @ViewBuilder let label: (Color) -> Label
    @State private var hovered = false

    var body: some View {
        Button(action: action) {
            label(hovered ? hoverColor : idleColor)
                .frame(minWidth: 26)
                .frame(height: 32)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .animation(.easeOut(duration: 0.09), value: hovered)
    }
}

private struct CloseGlyph: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: rect.minX, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY))
        path.move(to: CGPoint(x: rect.maxX, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.minX, y: rect.maxY))
        return path
    }
}
