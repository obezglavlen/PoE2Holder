import Foundation

/// Manages persistent app state: settings, game path, trade data.
/// Writes to UserDefaults for simple values and JSON files for bulk data.
@MainActor
final class DataStore {
    static let shared = DataStore()

    private let defaults = UserDefaults.standard
    private let cache = CacheStore()

    private enum Keys {
        static let gamePath = "gamePath"
        static let logPath = "logPath"
        static let prefixPath = "prefixPath"
        static let league = "league"
        static let hotkeyKey = "hotkeyKey"
        static let hotkeyModifiers = "hotkeyModifiers"
        static let quickHotkeyKey = "quickHotkeyKey"
        static let quickHotkeyModifiers = "quickHotkeyModifiers"
        static let repasteHotkeyKey = "repasteHotkeyKey"
        static let repasteHotkeyModifiers = "repasteHotkeyModifiers"
        static let isSetupComplete = "isSetupComplete"
        static let isOnlineOnly = "isOnlineOnly"
    }

    // MARK: - Game Path

    var gamePath: String? {
        get { defaults.string(forKey: Keys.gamePath) }
        set { defaults.set(newValue, forKey: Keys.gamePath) }
    }

    var logPath: String? {
        get { defaults.string(forKey: Keys.logPath) }
        set { defaults.set(newValue, forKey: Keys.logPath) }
    }

    var prefixPath: String? {
        get { defaults.string(forKey: Keys.prefixPath) }
        set { defaults.set(newValue, forKey: Keys.prefixPath) }
    }

    // MARK: - League & Status

    var league: String {
        get { defaults.string(forKey: Keys.league) ?? "Standard" }
        set { defaults.set(newValue, forKey: Keys.league) }
    }

    var isOnlineOnly: Bool {
        get { defaults.bool(forKey: Keys.isOnlineOnly) }
        set { defaults.set(newValue, forKey: Keys.isOnlineOnly) }
    }

    var isSetupComplete: Bool {
        get { defaults.bool(forKey: Keys.isSetupComplete) }
        set { defaults.set(newValue, forKey: Keys.isSetupComplete) }
    }

    // MARK: - Hotkey

    var hotkey: HotkeySettings {
        get {
            guard let key = defaults.string(forKey: Keys.hotkeyKey) else { return .default }
            return HotkeySettings(
                key: key,
                modifiers: defaults.integer(forKey: Keys.hotkeyModifiers)
            )
        }
        set {
            defaults.set(newValue.key, forKey: Keys.hotkeyKey)
            defaults.set(newValue.modifiers, forKey: Keys.hotkeyModifiers)
        }
    }

    var quickTradeHotkey: HotkeySettings {
        get {
            guard let key = defaults.string(forKey: Keys.quickHotkeyKey) else { return .quickTrade }
            return HotkeySettings(
                key: key,
                modifiers: defaults.integer(forKey: Keys.quickHotkeyModifiers)
            )
        }
        set {
            defaults.set(newValue.key, forKey: Keys.quickHotkeyKey)
            defaults.set(newValue.modifiers, forKey: Keys.quickHotkeyModifiers)
        }
    }

    var repasteHotkey: HotkeySettings {
        get {
            guard let key = defaults.string(forKey: Keys.repasteHotkeyKey) else { return .repaste }
            return HotkeySettings(
                key: key,
                modifiers: defaults.integer(forKey: Keys.repasteHotkeyModifiers)
            )
        }
        set {
            defaults.set(newValue.key, forKey: Keys.repasteHotkeyKey)
            defaults.set(newValue.modifiers, forKey: Keys.repasteHotkeyModifiers)
        }
    }

    // MARK: - Lifecycle

    func saveGameDiscovery(_ result: NivoVKLocator.DiscoveryResult) {
        gamePath = result.gamePath
        logPath = result.logPath
        prefixPath = result.prefixPath
        isSetupComplete = true
    }

    func clearGamePath() {
        gamePath = nil
        logPath = nil
        prefixPath = nil
        isSetupComplete = false
    }
}
