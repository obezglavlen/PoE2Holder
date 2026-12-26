import SwiftUI

/// Shown on first launch when no game path is configured.
struct OnboardingView: View {
    @Environment(AppModel.self) private var appModel
    @State private var selectedPath: String?
    @State private var discoveredResults: [NivoVKLocator.DiscoveryResult] = []
    @State private var isScanning = true
    @State private var manualPath = ""
    @State private var showManualPicker = false
    @State private var validationError: String?

    var body: some View {
        VStack(spacing: 0) {
            // Title
            VStack(spacing: 8) {
                Text("Welcome to Poe2Holder")
                    .font(.title)
                    .foregroundColor(Theme.accent)
                Text("Path of Exile 2 Companion")
                    .foregroundColor(Theme.textSecondary)
            }
            .padding(.top, 40)
            .padding(.bottom, 20)

            Divider().background(Theme.border)

            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    if isScanning {
                        scanningView
                    } else if !discoveredResults.isEmpty {
                        discoveredResultsView
                    } else {
                        noResultsView
                    }

                    // Manual path entry
                    manualPathSection

                    if let error = validationError {
                        Text(error)
                            .font(.caption)
                            .foregroundColor(Theme.corrupted)
                            .padding(.horizontal)
                    }
                }
                .padding()
            }

            // Continue button
            if selectedPath != nil {
                Button(action: confirmSetup) {
                    Text("Continue")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .tint(Theme.accent)
                .padding()
            }
        }
        .frame(width: 480, height: 520)
        .background(Theme.background)
        .onAppear { scanForGames() }
    }

    // MARK: - Scanning

    private var scanningView: some View {
        VStack(spacing: 16) {
            ProgressView()
                .scaleEffect(1.2)
                .tint(Theme.accent)
            Text("Looking for Path of Exile 2...")
                .foregroundColor(Theme.textSecondary)
            Text("Searching NivoVK prefixes and Steam libraries")
                .font(.caption)
                .foregroundColor(Theme.textMuted)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 40)
    }

    // MARK: - Results

    private var discoveredResultsView: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Discovered Installations")
                .font(.headline)
                .foregroundColor(Theme.textPrimary)

            ForEach(discoveredResults, id: \.gamePath) { result in
                discoveredCard(result)
            }
        }
    }

    private func discoveredCard(_ result: NivoVKLocator.DiscoveryResult) -> some View {
        Button(action: {
            selectedPath = result.gamePath
            validateSelected()
        }) {
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(result.displayName)
                            .font(.subheadline)
                            .foregroundColor(Theme.textPrimary)
                        Text("Prefix: \(result.prefixPath)")
                            .font(.caption)
                            .foregroundColor(Theme.textMuted)
                            .lineLimit(1)
                    }
                    Spacer()
                    Image(systemName: selectedPath == result.gamePath ? "checkmark.circle.fill" : "circle")
                        .foregroundColor(selectedPath == result.gamePath ? Theme.accent : Theme.textMuted)
                }

                HStack(spacing: 12) {
                    Label("Game found", systemImage: "checkmark")
                        .font(.caption2)
                        .foregroundColor(.green)
                    if result.logPath.contains("Client.txt") {
                        Label("Log found", systemImage: "checkmark")
                            .font(.caption2)
                            .foregroundColor(.green)
                    }
                    if result.configPath != nil {
                        Label("Config found", systemImage: "checkmark")
                            .font(.caption2)
                            .foregroundColor(.green)
                    }
                }
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(selectedPath == result.gamePath ? Theme.surfaceHigh : Theme.surface)
            .cornerRadius(8)
            .overlay(
                RoundedRectangle(cornerRadius: 8)
                    .stroke(selectedPath == result.gamePath ? Theme.accent : Theme.border, lineWidth: selectedPath == result.gamePath ? 1.5 : 1)
            )
        }
        .buttonStyle(.plain)
    }

    private var noResultsView: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("No installations found automatically")
                .font(.headline)
                .foregroundColor(Theme.textSecondary)
            Text("Make sure Path of Exile 2 is installed in your NivoVK prefix or enter the path manually below.")
                .font(.caption)
                .foregroundColor(Theme.textMuted)
        }
    }

    // MARK: - Manual path

    private var manualPathSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Manual Path")
                .font(.headline)
                .foregroundColor(Theme.textPrimary)

            HStack {
                TextField("e.g. ~/Library/Application Support/NivoVK/prefix/drive_c/.../Path of Exile 2", text: $manualPath)
                    .textFieldStyle(.roundedBorder)
                    .font(.caption)
                    .truncationMode(.middle)

                Button("Browse...") {
                    showManualPicker = true
                }
                .buttonStyle(.bordered)
                .tint(Theme.accent)
                .font(.caption)
            }

            Button("Validate") {
                if let result = NivoVKLocator.validateGamePath(manualPath) {
                    selectedPath = result.gamePath
                    discoveredResults = [result]
                    validationError = nil
                } else {
                    validationError = "Invalid game path. Make sure it contains PathOfExile2.exe or similar."
                    selectedPath = nil
                }
            }
            .buttonStyle(.bordered)
            .tint(Theme.accentDim)
            .font(.caption)
        }
        .fileImporter(isPresented: $showManualPicker, allowedContentTypes: [.folder]) { result in
            switch result {
            case .success(let url):
                manualPath = url.path
                if let discovery = NivoVKLocator.validateGamePath(url.path) {
                    selectedPath = discovery.gamePath
                    discoveredResults = [discovery]
                    validationError = nil
                } else {
                    validationError = "Invalid game path. Make sure it contains PathOfExile2.exe or similar."
                }
            case .failure:
                break
            }
        }
    }

    private func validateSelected() {
        guard let path = selectedPath else { return }
        if NivoVKLocator.validateGamePath(path) != nil {
            validationError = nil
        } else {
            validationError = "Could not validate the selected path."
        }
    }

    private func confirmSetup() {
        guard let path = selectedPath,
              let result = NivoVKLocator.validateGamePath(path) else {
            validationError = "Invalid selection."
            return
        }

        appModel.gamePath = result.gamePath
        appModel.isSetupComplete = true

        // Persist to DataStore
        let store = DataStore.shared
        store.saveGameDiscovery(result)

        // Dismiss onboarding
        NSApplication.shared.keyWindow?.close()
    }

    private func scanForGames() {
        DispatchQueue.global().async {
            let results = NivoVKLocator.discover()
            DispatchQueue.main.async {
                discoveredResults = results
                isScanning = false
                if results.count == 1 {
                    selectedPath = results[0].gamePath
                }
            }
        }
    }
}
