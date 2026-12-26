import AppKit
import CoreGraphics
import ApplicationServices

struct AutoCopyOutcome {
    let trusted: Bool
    let beforeChangeCount: Int?
    let didChange: Bool
    let targetName: String?
}

/// Sends the in-game advanced-copy key combo (Control+Option+Command+C) to the game and
/// waits for the pasteboard to actually change.
@MainActor
enum AutoCopy {
    private static var lastExternalApp: NSRunningApplication?
    private static var activationObserver: NSObjectProtocol?

    /// Remember the last non-Poe2Holder app so the copy goes to the game even when our panel was key.
    static func startTracking() {
        guard activationObserver == nil else { return }
        let ownBundleID = Bundle.main.bundleIdentifier

        if let front = NSWorkspace.shared.frontmostApplication,
           front.bundleIdentifier != ownBundleID,
           !front.isTerminated {
            lastExternalApp = front
        }

        activationObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didActivateApplicationNotification,
            object: nil,
            queue: .main
        ) { _ in
            Task { @MainActor in
                guard let app = NSWorkspace.shared.frontmostApplication,
                      app.bundleIdentifier != ownBundleID,
                      !app.isTerminated else { return }
                lastExternalApp = app
            }
        }
    }

    static func accessibilityTrusted() -> Bool {
        AXIsProcessTrusted()
    }

    static func requestAccessibility() {
        // Literal key matches kAXTrustedCheckOptionPrompt; the SDK symbol is a non-Sendable global under Swift 6.
        let options = ["AXTrustedCheckOptionPrompt" as CFString: true] as CFDictionary
        _ = AXIsProcessTrustedWithOptions(options)
    }

    static func openAccessibilitySettings() {
        guard let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility") else { return }
        NSWorkspace.shared.open(url)
    }

    static func sendAdvancedCopy() async -> AutoCopyOutcome {
        guard accessibilityTrusted() else {
            Logger.log("Accessibility not trusted; cannot auto-copy")
            requestAccessibility()
            return AutoCopyOutcome(trusted: false, beforeChangeCount: nil, didChange: false, targetName: nil)
        }

        let target = resolveTarget()
        if let target, !target.isActive {
            target.activate(options: [.activateAllWindows, .activateIgnoringOtherApps])
            try? await Task.sleep(nanoseconds: 150_000_000)
        }

        let before = NSPasteboard.general.changeCount
        await postAdvancedCopy(to: target?.processIdentifier)

        let targetName = target?.localizedName
        let pidText = target.map { String($0.processIdentifier) } ?? "none"
        Logger.log("Auto-copy sent: Control+Option+Command+C to \(targetName ?? "unknown") pid=\(pidText) before=\(before)")

        var didChange = false
        for _ in 0..<40 {
            try? await Task.sleep(nanoseconds: 50_000_000)
            let now = NSPasteboard.general.changeCount
            if now != before {
                Logger.log("Clipboard changed after auto-copy: \(now) (delta \(now - before))")
                didChange = true
                break
            }
        }

        return AutoCopyOutcome(
            trusted: true,
            beforeChangeCount: before,
            didChange: didChange,
            targetName: targetName
        )
    }

    // MARK: - Private

    private static func resolveTarget() -> NSRunningApplication? {
        let ownBundleID = Bundle.main.bundleIdentifier
        if let front = NSWorkspace.shared.frontmostApplication,
           front.bundleIdentifier != ownBundleID,
           !front.isTerminated {
            return front
        }
        if let last = lastExternalApp, !last.isTerminated {
            return last
        }
        return nil
    }

    /// Wine needs real modifier key-down/up events, not just flags on the C event.
    private static func postAdvancedCopy(to pid: pid_t?) async {
        let source = CGEventSource(stateID: .hidSystemState)
        let chord: CGEventFlags = [.maskControl, .maskAlternate, .maskCommand]
        let controlOption: CGEventFlags = [.maskControl, .maskAlternate]

        func post(_ keyCode: CGKeyCode, _ isDown: Bool, _ flags: CGEventFlags) {
            guard let event = CGEvent(keyboardEventSource: source, virtualKey: keyCode, keyDown: isDown) else { return }
            event.flags = flags
            if let pid {
                event.postToPid(pid)
            } else {
                event.post(tap: .cghidEventTap)
            }
        }

        let steps: [(CGKeyCode, Bool, CGEventFlags)] = [
            (59, true, .maskControl),              // Control down
            (58, true, controlOption),             // Option down
            (55, true, chord),                     // Command down
            (8, true, chord),                      // C down
            (8, false, chord),                     // C up
            (55, false, controlOption),            // Command up
            (58, false, .maskControl),             // Option up
            (59, false, []),                       // Control up
        ]

        for (index, step) in steps.enumerated() {
            post(step.0, step.1, step.2)
            if index < steps.count - 1 {
                try? await Task.sleep(nanoseconds: 20_000_000)
            }
        }
    }
}
