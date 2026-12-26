import SwiftUI

struct SettingsView: View {
    @Environment(AppModel.self) private var appModel

    var body: some View {
        TabView {
            GameSettingsView()
                .tabItem { Label("Game", systemImage: "gamecontroller") }
            HotkeySettingsView()
                .tabItem { Label("Hotkeys", systemImage: "keyboard") }
            CacheSettingsView()
                .tabItem { Label("Cache", systemImage: "archivebox") }
        }
        .frame(width: 480, height: 380)
        .background(Theme.background)
    }
}

struct GameSettingsView: View {
    @Environment(AppModel.self) private var appModel
    @State private var showFilePicker = false
    @State private var showRescan = false
    @State private var validationMessage: String?
    @State private var manualPath = ""
    @State private var discoveredResults: [NivoVKLocator.DiscoveryResult] = []
    @State private var isScanning = false

    var body: some View {
        ScrollView {
            Form {
                Section {
                    VStack(alignment: .leading, spacing: 12) {
                        Text("Game Location")
                            .font(.headline)
                            .foregroundColor(.primary)

                        if let path = appModel.gamePath {
                            HStack {
                                Image(systemName: "checkmark.seal.fill")
                                    .foregroundColor(.green)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text("Path of Exile 2")
                                        .font(.subheadline)
                                    Text(path)
                                        .font(.caption)
                                        .foregroundColor(.secondary)
                                        .lineLimit(2)
                                    if let log = appModel.logPath {
                                        Text("Log: \(log)")
                                            .font(.caption2)
                                            .foregroundColor(.secondary)
                                            .lineLimit(1)
                                    }
                                }
                            }
                            .padding(10)
                            .background(Theme.surface)
                            .cornerRadius(6)
                        } else {
                            HStack {
                                Image(systemName: "exclamationmark.triangle.fill")
                                    .foregroundColor(.orange)
                                Text("No game location configured")
                                    .foregroundColor(.secondary)
                            }
                        }
                    }

                    HStack {
                        Button(showRescan ? "Scanning..." : "Rescan") {
                            performScan()
                        }
                        .disabled(showRescan || isScanning)

                        Button("Browse...") {
                            showFilePicker = true
                        }

                        if appModel.gamePath != nil {
                            Button("Clear") {
                                DataStore.shared.clearGamePath()
                                appModel.gamePath = nil
                                appModel.logPath = nil
                                validationMessage = nil
                            }
                            .foregroundColor(.red)
                        }
                    }

                    // Discovered results
                    if isScanning {
                        HStack(spacing: 8) {
                            ProgressView()
                                .scaleEffect(0.8)
                            Text("Scanning NivoVK prefix...")
                                .font(.caption)
                                .foregroundColor(.secondary)
                        }
                    }

                    ForEach(discoveredResults, id: \.gamePath) { result in
                        Button(action: { selectDiscovered(result) }) {
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(result.executable)
                                        .font(.caption)
                                        .foregroundColor(.primary)
                                    Text(result.gamePath)
                                        .font(.caption2)
                                        .foregroundColor(.secondary)
                                        .lineLimit(1)
                                }
                                Spacer()
                                if appModel.gamePath == result.gamePath {
                                    Image(systemName: "checkmark.circle.fill")
                                        .foregroundColor(Theme.accent)
                                }
                            }
                            .padding(8)
                            .background(appModel.gamePath == result.gamePath ? Theme.surfaceHigh : Theme.surface)
                            .cornerRadius(6)
                        }
                        .buttonStyle(.plain)
                    }

                    if let msg = validationMessage {
                        Text(msg)
                            .font(.caption)
                            .foregroundColor(Theme.corrupted)
                    }
                } header: {
                    Text("Path of Exile 2")
                }

                Section {
                    HStack {
                        Text("League:")
                        TextField("Standard", text: Binding(
                            get: { appModel.currentLeague },
                            set: { appModel.currentLeague = $0; DataStore.shared.league = $0 }
                        ))
                        .textFieldStyle(.roundedBorder)
                        .frame(width: 160)
                    }
                }
            }
            .formStyle(.grouped)
        }
        .fileImporter(isPresented: $showFilePicker, allowedContentTypes: [.folder]) { result in
            switch result {
            case .success(let url):
                if let discovery = NivoVKLocator.validateGamePath(url.path) {
                    selectDiscovered(discovery)
                } else {
                    validationMessage = "Invalid game folder. Must contain PoE2 executables."
                }
            case .failure:
                break
            }
        }
    }

    private func performScan() {
        isScanning = true
        discoveredResults = []

        Task { @MainActor in
            let results = await Task.detached { NivoVKLocator.discover() }.value
            discoveredResults = results
            isScanning = false
        }
    }

    private func selectDiscovered(_ result: NivoVKLocator.DiscoveryResult) {
        DataStore.shared.saveGameDiscovery(result)
        appModel.gamePath = result.gamePath
        appModel.logPath = result.logPath
        validationMessage = nil
    }
}

// MARK: - Hotkeys

struct HotkeySettingsView: View {
    @Environment(AppModel.self) private var appModel
    @State private var accessibilityGranted = AutoCopy.accessibilityTrusted()

    var body: some View {
        Form {
            Section {
                HotkeyEditor(
                    title: "Price Check",
                    subtitle: "Reads the clipboard, opens the floating panel and searches all mods",
                    settings: appModel.hotkey
                ) { settings in
                    appModel.hotkey = settings
                    DataStore.shared.hotkey = settings
                    applyHotkeys()
                }

                HotkeyEditor(
                    title: "Quick Trade Search",
                    subtitle: "Opens the floating panel without searching so you can pick mods",
                    settings: appModel.quickTradeHotkey
                ) { settings in
                    appModel.quickTradeHotkey = settings
                    DataStore.shared.quickTradeHotkey = settings
                    applyHotkeys()
                }

                HotkeyEditor(
                    title: "Re-paste and Check",
                    subtitle: "Re-reads the clipboard and searches with the mods currently toggled",
                    settings: appModel.repasteHotkey
                ) { settings in
                    appModel.repasteHotkey = settings
                    DataStore.shared.repasteHotkey = settings
                    applyHotkeys()
                }
            } header: {
                Text("Global Hotkeys")
            }

            Section {
                HStack {
                    Text("Accessibility")
                    Spacer()
                    Text(accessibilityGranted ? "Granted" : "Not granted")
                        .foregroundColor(accessibilityGranted ? .green : .orange)
                }
                HStack {
                    Button("Open Accessibility Settings") {
                        AutoCopy.openAccessibilitySettings()
                    }
                    Button("Re-check") {
                        accessibilityGranted = AutoCopy.accessibilityTrusted()
                    }
                }
                Text("Auto-copy sends Control+Option+Command+C to the game before reading the clipboard.")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
            } header: {
                Text("Auto-copy")
            }
        }
        .formStyle(.grouped)
        .onAppear {
            accessibilityGranted = AutoCopy.accessibilityTrusted()
        }
    }

    private func applyHotkeys() {
        appModel.onHotkeysChanged?()
        let summary = [
            appModel.hotkey.displayString,
            appModel.quickTradeHotkey.displayString,
            appModel.repasteHotkey.displayString,
        ].joined(separator: ", ")
        Logger.log("Hotkeys updated: \(summary)")
    }
}

/// Modifier toggles + key picker for one shortcut. Saves automatically on change.
struct HotkeyEditor: View {
    let title: String
    let subtitle: String
    let onSave: (HotkeySettings) -> Void

    @State private var key: String
    @State private var useOption: Bool
    @State private var useControl: Bool
    @State private var useCommand: Bool
    @State private var useShift: Bool

    private let availableKeys = Array("abcdefghijklmnopqrstuvwxyz1234567890".uppercased()).map { String($0) }

    init(title: String, subtitle: String, settings: HotkeySettings, onSave: @escaping (HotkeySettings) -> Void) {
        self.title = title
        self.subtitle = subtitle
        self.onSave = onSave
        _key = State(initialValue: settings.key)
        _useOption = State(initialValue: settings.modifiers & 1_048_576 != 0)
        _useControl = State(initialValue: settings.modifiers & 524_288 != 0)
        _useCommand = State(initialValue: settings.modifiers & 262_144 != 0)
        _useShift = State(initialValue: settings.modifiers & 131_072 != 0)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.subheadline.weight(.semibold))
                    Text(subtitle)
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                Text(currentSettings.displayString)
                    .font(.system(.caption, design: .monospaced).weight(.semibold))
                    .foregroundStyle(Theme.accent)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(Theme.surface)
                    .clipShape(RoundedRectangle(cornerRadius: 5))
            }

            HStack(spacing: 8) {
                HStack(spacing: 4) {
                    Toggle("⌥", isOn: $useOption)
                    Toggle("⌃", isOn: $useControl)
                    Toggle("⌘", isOn: $useCommand)
                    Toggle("⇧", isOn: $useShift)
                }
                .toggleStyle(.button)

                Picker("Key", selection: $key) {
                    ForEach(availableKeys, id: \.self) { k in
                        Text(k).tag(k.lowercased())
                    }
                }
                .labelsHidden()
                .frame(width: 70)
            }
        }
        .onChange(of: currentSettings) { _, newValue in
            onSave(newValue)
        }
    }

    private var currentSettings: HotkeySettings {
        let modifiers = (useOption ? 1_048_576 : 0) |
            (useControl ? 524_288 : 0) |
            (useCommand ? 262_144 : 0) |
            (useShift ? 131_072 : 0)
        return HotkeySettings(key: key, modifiers: modifiers)
    }
}

// MARK: - Cache

struct CacheSettingsView: View {
    @Environment(AppModel.self) private var appModel
    @State private var cacheSize = "—"
    @State private var showClearConfirmation = false

    var body: some View {
        Form {
            Section {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Cache Management")
                        .font(.headline)

                    HStack {
                        Text("Cache directory:")
                            .font(.caption)
                            .foregroundColor(.secondary)
                        Text("~/Library/Application Support/Poe2Holder/cache/")
                            .font(.caption)
                            .foregroundColor(.primary)
                    }

                    HStack {
                        Text("Estimated size:")
                            .font(.caption)
                            .foregroundColor(.secondary)
                        Text(cacheSize)
                            .font(.caption)
                            .foregroundColor(.primary)
                    }

                    Button("Clear All Cache") {
                        showClearConfirmation = true
                    }
                    .foregroundColor(.red)
                }
            }

            Section {
                Text("Cache durations are automatic:\n• Trade data: 24 hours\n• Price checks: 5 minutes\n• Currency rates: 15 minutes\n• Empty results: 2 minutes")
                    .font(.caption2)
                    .foregroundColor(.secondary)
            } header: {
                Text("Cache Rules")
            }
        }
        .formStyle(.grouped)
        .confirmationDialog("Clear Cache?", isPresented: $showClearConfirmation) {
            Button("Clear All", role: .destructive) {
                Task { @MainActor in
                    if let cache = appModel.cacheStore {
                            await cache.clearAll()
                        }
                        cacheSize = "0 MB"
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This will remove all cached trade data, price checks, and currency rates. Nothing is lost — it will be re-fetched as needed.")
        }
        .onAppear { refreshSize() }
    }

    private func refreshSize() {
        Task { @MainActor in
            if let cache = appModel.cacheStore {
                let byteCount = await cache.sizeBytes()
                if byteCount > 1_048_576 {
                    cacheSize = String(format: "%.1f MB", Double(byteCount) / 1_048_576.0)
                } else if byteCount > 1_024 {
                    cacheSize = String(format: "%.1f KB", Double(byteCount) / 1_024.0)
                } else {
                    cacheSize = "\(byteCount) B"
                }
            }
        }
    }
}
