import Foundation

/// Discovers Path of Exile 2 install locations inside a NivoVK Wine prefix.
struct NivoVKLocator {
    struct DiscoveryResult: Sendable {
        /// The wine prefix path (contains drive_c)
        let prefixPath: String
        /// The game install path (contains PathOfExile2.exe or similar)
        let gamePath: String
        /// The log file path (gamePath/logs/Client.txt)
        let logPath: String
        /// The config file path (drive_c/users/.../poe2_production_Config.ini)
        let configPath: String?
        /// The executable found
        let executable: String
        /// Human-readable description
        let displayName: String
    }

    /// Known PoE2 executable names in priority order
    private static let executableNames = [
        "PathOfExileSteam.exe",
        "PathOfExile2.exe",
        "PathOfExile2_x64.exe",
    ]

    /// Known Steam appid for PoE2
    private static let poe2AppID = "2694490"

    // MARK: - Public API

    /// Returns all discovered PoE2 installations, ordered by confidence.
    /// Empty if nothing found — caller should show onboarding.
    static func discover() -> [DiscoveryResult] {
        var results: [DiscoveryResult] = []

        // 1. Check NIVOVK_PREFIX env var
        if let envPath = ProcessInfo.processInfo.environment["NIVOVK_PREFIX"],
           let result = checkPrefix(envPath) {
            results.append(result)
        }

        // 2. Check NIVOVK_HOME + /prefix
        if let homePath = ProcessInfo.processInfo.environment["NIVOVK_HOME"],
           let result = checkPrefix((homePath as NSString).appendingPathComponent("prefix")) {
            results.append(result)
        }

        // 3. Default NivoVK prefix
        let defaultPrefix = NSHomeDirectory() + "/Library/Application Support/NivoVK/prefix"
        if let result = checkPrefix(defaultPrefix) {
            results.append(result)
        }

        // 4. Scan NivoVK config for custom game entries
        results.append(contentsOf: scanNivoVKConfig())

        // 5. Scan NivoVK Steam library for PoE2
        results.append(contentsOf: scanSteamLibrary(prefix: defaultPrefix))

        // Deduplicate by game path
        var seen: Set<String> = []
        return results.filter { seen.insert($0.gamePath).inserted }
    }

    /// Validates that a game path contains PoE2 files. Returns nil if not valid.
    static func validateGamePath(_ path: String) -> DiscoveryResult? {
        let fm = FileManager.default

        // Find a PoE2 executable
        let possibleExes = executableNames.compactMap { name -> String? in
            let full = (path as NSString).appendingPathComponent(name)
            return fm.fileExists(atPath: full) ? full : nil
        }

        guard let exe = possibleExes.first else {
            // Also try one level up (if pointed at a subfolder)
            let parent = (path as NSString).deletingLastPathComponent
            for name in executableNames {
                let full = (parent as NSString).appendingPathComponent(name)
                if fm.fileExists(atPath: full) {
                    return buildResult(prefix: inferPrefix(from: full),
                                     gamePath: parent,
                                     executable: name)
                }
            }
            return nil
        }

        return buildResult(prefix: inferPrefix(from: exe),
                         gamePath: path,
                         executable: (exe as NSString).lastPathComponent)
    }

    // MARK: - Private

    private static func checkPrefix(_ prefix: String) -> DiscoveryResult? {
        let fm = FileManager.default
        let driveC = (prefix as NSString).appendingPathComponent("drive_c")

        guard fm.fileExists(atPath: driveC) else { return nil }

        // Common PoE2 install locations within a Wine prefix
        let searchPaths = [
            (driveC as NSString).appendingPathComponent("Program Files (x86)/Grinding Gear Games/Path of Exile 2"),
            (driveC as NSString).appendingPathComponent("Program Files/Grinding Gear Games/Path of Exile 2"),
            (driveC as NSString).appendingPathComponent("Program Files (x86)/Steam/steamapps/common/Path of Exile 2"),
        ]

        for searchPath in searchPaths {
            if let result = validateGamePath(searchPath) {
                return result
            }
        }

        // Fallback: scan steamapps from libraryfolders
        let results = scanSteamLibrary(prefix: prefix)
        return results.first
    }

    private static func scanNivoVKConfig() -> [DiscoveryResult] {
        let configPath = NSHomeDirectory() + "/Library/Application Support/NivoVK/config.json"
        guard let data = try? Data(contentsOf: URL(fileURLWithPath: configPath)),
              let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let custom = json["custom_games"] as? [[String: Any]] else {
            return []
        }

        var results: [DiscoveryResult] = []
        for entry in custom {
            guard let name = entry["name"] as? String,
                  let exe = entry["exe"] as? String,
                  name.localizedCaseInsensitiveContains("path of exile") else { continue }

            let gameDir = (exe as NSString).deletingLastPathComponent
            if let result = buildResult(prefix: inferPrefix(from: gameDir),
                                       gamePath: gameDir,
                                       executable: (exe as NSString).lastPathComponent) {
                results.append(result)
            }
        }
        return results
    }

    private static func scanSteamLibrary(prefix: String) -> [DiscoveryResult] {
        let fm = FileManager.default
        let steamapps = (prefix as NSString).appendingPathComponent("drive_c/Program Files (x86)/Steam/steamapps")

        // Check if PoE2 appmanifest exists
        let manifestPath = (steamapps as NSString).appendingPathComponent("appmanifest_\(poe2AppID).acf")
        guard fm.fileExists(atPath: manifestPath),
              let content = try? String(contentsOfFile: manifestPath, encoding: .utf8) else {
            // Try libraryfolders.vdf for secondary libraries
            return scanSecondaryLibraries(prefix: prefix)
        }

        // Parse installdir from manifest
        var installdir: String?
        for line in content.components(separatedBy: "\n") {
            let trimmed = line.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmed.hasPrefix("\"installdir\"") {
                let parts = trimmed.components(separatedBy: "\"")
                if parts.count >= 4 { installdir = parts[3] }
                break
            }
        }

        if let dir = installdir, !dir.isEmpty {
            let gamePath = (steamapps as NSString).appendingPathComponent("common/\(dir)")
            if let result = validateGamePath(gamePath) {
                return [result]
            }
        }

        return []
    }

    private static func scanSecondaryLibraries(prefix: String) -> [DiscoveryResult] {
        let fm = FileManager.default
        let steamapps = (prefix as NSString).appendingPathComponent("drive_c/Program Files (x86)/Steam/steamapps")
        let vdfPath = (steamapps as NSString).appendingPathComponent("libraryfolders.vdf")

        guard let vdf = try? String(contentsOfFile: vdfPath, encoding: .utf8) else { return [] }

        var results: [DiscoveryResult] = []
        for line in vdf.components(separatedBy: "\n") {
            let trimmed = line.trimmingCharacters(in: .whitespacesAndNewlines)
            guard trimmed.hasPrefix("\"path\"") else { continue }
            let parts = trimmed.components(separatedBy: "\"")
            guard parts.count >= 4 else { continue }

            // Convert Wine path to POSIX
            let winPath = parts[3]
            let posixPath = winePathToPosix(winPath, prefix: prefix)
            let libSteamapps = (posixPath as NSString).appendingPathComponent("steamapps")

            let manifestPath = (libSteamapps as NSString).appendingPathComponent("appmanifest_\(poe2AppID).acf")
            guard fm.fileExists(atPath: manifestPath),
                  let content = try? String(contentsOfFile: manifestPath, encoding: .utf8) else { continue }

            var installdir: String?
            for mline in content.components(separatedBy: "\n") {
                let trimmed = mline.trimmingCharacters(in: .whitespacesAndNewlines)
                if trimmed.hasPrefix("\"installdir\"") {
                    let mparts = trimmed.components(separatedBy: "\"")
                    if mparts.count >= 4 { installdir = mparts[3] }
                    break
                }
            }

            guard let dir = installdir, !dir.isEmpty else { continue }
            let gamePath = (libSteamapps as NSString).appendingPathComponent("common/\(dir)")
            if let result = validateGamePath(gamePath) {
                results.append(result)
            }
        }
        return results
    }

    // MARK: - Helpers

    private static func buildResult(prefix: String, gamePath: String, executable: String) -> DiscoveryResult? {
        let fm = FileManager.default
        guard fm.fileExists(atPath: gamePath) else { return nil }

        let logPath = (gamePath as NSString).appendingPathComponent("logs/Client.txt")

        // Derive config path: drive_c/users/<user>/Documents/My Games/Path of Exile 2/poe2_production_Config.ini
        let driveC = (prefix as NSString).appendingPathComponent("drive_c")
        let usersPath = (driveC as NSString).appendingPathComponent("users")
        var configPath: String?

        // Try to find the actual user folder
        if let users = try? fm.contentsOfDirectory(atPath: usersPath) {
            for user in users {
                if user == "Public" || user == "Default" || user == "All Users" { continue }
                let candidate = (usersPath as NSString)
                    .appendingPathComponent("\(user)/Documents/My Games/Path of Exile 2/poe2_production_Config.ini")
                if fm.fileExists(atPath: candidate) {
                    configPath = candidate
                    break
                }
            }
        }

        // Also try crossover user folder
        if configPath == nil {
            let crossUser = (driveC as NSString)
                .appendingPathComponent("users/crossover/Documents/My Games/Path of Exile 2/poe2_production_Config.ini")
            if fm.fileExists(atPath: crossUser) { configPath = crossUser }
        }

        let displayName = "PoE2 (\(executable)) — \((prefix as NSString).lastPathComponent)"

        return DiscoveryResult(
            prefixPath: prefix,
            gamePath: gamePath,
            logPath: logPath,
            configPath: configPath,
            executable: executable,
            displayName: displayName
        )
    }

    private static func inferPrefix(from path: String) -> String {
        // Walk up from the path to find the Wine prefix (the folder containing drive_c)
        var current = path
        let fm = FileManager.default
        for _ in 0..<10 {
            let parent = (current as NSString).deletingLastPathComponent
            if parent == current || parent == "/" { break }
            let driveC = (parent as NSString).appendingPathComponent("drive_c")
            if fm.fileExists(atPath: driveC) { return parent }
            current = parent
        }
        // Fallback: NivoVK default
        return NSHomeDirectory() + "/Library/Application Support/NivoVK/prefix"
    }

    private static func winePathToPosix(_ winPath: String, prefix: String) -> String {
        var p = winPath.replacingOccurrences(of: "\\\\", with: "/")
        p = p.replacingOccurrences(of: "\\", with: "/")

        guard p.count >= 2, p[p.index(p.startIndex, offsetBy: 1)] == ":" else { return p }
        let drive = String(p.prefix(1)).lowercased()
        var rest = String(p.dropFirst(2))
        while rest.hasPrefix("/") { rest = String(rest.dropFirst()) }

        // Check dosdevices symlink
        let dosLink = (prefix as NSString).appendingPathComponent("dosdevices/\(drive):")
        let resolved = (dosLink as NSString).resolvingSymlinksInPath
        if resolved != dosLink {
            return (resolved as NSString).appendingPathComponent(rest)
        }

        if drive == "z" {
            return "/" + rest
        }
        if drive == "c" {
            return ((prefix as NSString).appendingPathComponent("drive_c") as NSString)
                .appendingPathComponent(rest)
        }
        return p
    }
}
