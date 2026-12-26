import SwiftUI
import AppKit
import Carbon

/// The global hotkey actions the app can register.
enum HotkeyAction: UInt32, CaseIterable {
    case priceCheck = 1
    case quickTrade = 2
    case repasteCheck = 3
}

/// Manages global hotkeys for triggering price checks.
/// Uses Carbon Events for system-wide hotkey registration.
@MainActor
@Observable
final class HotkeyManager {
    var isEnabled = false
    var hotkeys: [HotkeyAction: HotkeySettings] = [:]
    var onTrigger: ((HotkeyAction) -> Void)?

    private var eventHandlerRef: EventHandlerRef?
    private var hotkeyRefs: [EventHotKeyRef] = []

    /// Register all configured global hotkeys. Call after settings change or app startup.
    func register() {
        unregister()

        let eventSpec = [
            EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: OSType(kEventHotKeyPressed))
        ]

        let selfPtr = Unmanaged.passUnretained(self).toOpaque()

        let status = InstallEventHandler(
            GetApplicationEventTarget(),
            { _, event, userData in
                guard let userData = userData else { return OSStatus(eventNotHandledErr) }
                let manager = Unmanaged<HotkeyManager>.fromOpaque(userData).takeUnretainedValue()
                var hotkeyID = EventHotKeyID()
                GetEventParameter(
                    event,
                    EventParamName(kEventParamDirectObject),
                    EventParamType(typeEventHotKeyID),
                    nil,
                    MemoryLayout<EventHotKeyID>.size,
                    nil,
                    &hotkeyID
                )
                guard let action = HotkeyAction(rawValue: hotkeyID.id) else { return noErr }
                Task { @MainActor in
                    manager.onTrigger?(action)
                }
                return noErr
            },
            1,
            eventSpec,
            selfPtr,
            &eventHandlerRef
        )

        guard status == noErr else { return }

        var anyRegistered = false
        for action in HotkeyAction.allCases {
            guard let settings = hotkeys[action],
                  settings.modifiers != 0,
                  let keyCode = keyCodeFor(character: settings.key) else { continue }

            // Convert our modifier flags to Carbon modifiers
            var carbonModifiers: UInt32 = 0
            if settings.modifiers & 1_048_576 != 0 { carbonModifiers |= UInt32(optionKey) }
            if settings.modifiers & 524_288 != 0 { carbonModifiers |= UInt32(controlKey) }
            if settings.modifiers & 262_144 != 0 { carbonModifiers |= UInt32(cmdKey) }
            if settings.modifiers & 131_072 != 0 { carbonModifiers |= UInt32(shiftKey) }

            var ref: EventHotKeyRef?
            let hotkeyID = EventHotKeyID(signature: OSType(0x504F4532), id: action.rawValue) // "POE2"
            let regStatus = RegisterEventHotKey(
                UInt32(keyCode),
                carbonModifiers,
                hotkeyID,
                GetApplicationEventTarget(),
                0,
                &ref
            )
            if regStatus == noErr, let ref {
                hotkeyRefs.append(ref)
                anyRegistered = true
            } else {
                Logger.log("Hotkey registration failed for \(action): \(regStatus)")
            }
        }

        isEnabled = anyRegistered
    }

    /// Unregister all hotkeys.
    func unregister() {
        for ref in hotkeyRefs {
            UnregisterEventHotKey(ref)
        }
        hotkeyRefs.removeAll()
        if let handler = eventHandlerRef {
            RemoveEventHandler(handler)
            eventHandlerRef = nil
        }
        isEnabled = false
    }

    // MARK: - Private

    private func keyCodeFor(character: String) -> Int? {
        let char = character.lowercased().first
        guard let char = char else { return nil }

        let map: [Character: Int] = [
            "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7,
            "c": 8, "v": 9, "b": 11, "q": 12, "w": 13, "e": 14, "r": 15,
            "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22,
            "5": 23, "=": 24, "9": 25, "7": 26, "-": 27, "8": 28, "0": 29,
            "]": 30, "o": 31, "u": 32, "[": 33, "i": 34, "p": 35,
            "l": 37, "j": 38, "'": 39, "k": 40, ";": 41, "\\": 42,
            ",": 43, "/": 44, "n": 45, "m": 46, ".": 47,
        ]
        return map[char]
    }
}
