import SwiftUI
import AppKit

struct ContentView: View {
    @Environment(AppModel.self) private var appModel
    @State private var accessibilityGranted = AutoCopy.accessibilityTrusted()

    var body: some View {
        @Bindable var appModel = appModel
        VStack(spacing: 0) {
            if !accessibilityGranted {
                AccessibilityGuideView(
                    compact: true,
                    onOpenSettings: { AutoCopy.openAccessibilitySettings() },
                    onRecheck: { refreshAccessibility() }
                )
                .padding(.horizontal, 10)
                .padding(.top, 10)
            }

            TabView(selection: $appModel.selectedTab) {
                PriceCheckView()
                    .tabItem { Label("Price Check", systemImage: "tag") }
                    .tag(AppModel.Tab.priceCheck)

                ItemInfoView()
                    .tabItem { Label("Item Info", systemImage: "info.circle") }
                    .tag(AppModel.Tab.itemInfo)

                WaystonesView()
                    .tabItem { Label("Waystones", systemImage: "diamond") }
                    .tag(AppModel.Tab.waystones)

                TradeView()
                    .tabItem { Label("Trade", systemImage: "arrow.triangle.swap") }
                    .tag(AppModel.Tab.trade)

                CraftView()
                    .tabItem { Label("Craft", systemImage: "hammer") }
                    .tag(AppModel.Tab.craft)
            }
        }
        .background(Theme.background)
        .onAppear { refreshAccessibility() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            refreshAccessibility()
        }
    }

    private func refreshAccessibility() {
        accessibilityGranted = AutoCopy.accessibilityTrusted()
    }
}
