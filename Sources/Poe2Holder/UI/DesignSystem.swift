import SwiftUI
import AppKit

// MARK: - Primitives

/// A square rotated 45°, inscribed in its rect — the Reliquary diamond glyph.
struct PoDiamond: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: rect.midX, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.midY))
        path.addLine(to: CGPoint(x: rect.midX, y: rect.maxY))
        path.addLine(to: CGPoint(x: rect.minX, y: rect.midY))
        path.closeSubpath()
        return path
    }
}

/// Four L-shaped corner brackets, `legLength` pt legs. Stroke with a 1pt line.
struct CornerBrackets: Shape {
    var legLength: CGFloat = 8

    func path(in rect: CGRect) -> Path {
        let r = rect.insetBy(dx: 0.5, dy: 0.5)
        let l = min(legLength, min(r.width, r.height) / 2)
        var path = Path()
        // top-leading
        path.move(to: CGPoint(x: r.minX, y: r.minY + l))
        path.addLine(to: CGPoint(x: r.minX, y: r.minY))
        path.addLine(to: CGPoint(x: r.minX + l, y: r.minY))
        // top-trailing
        path.move(to: CGPoint(x: r.maxX - l, y: r.minY))
        path.addLine(to: CGPoint(x: r.maxX, y: r.minY))
        path.addLine(to: CGPoint(x: r.maxX, y: r.minY + l))
        // bottom-trailing
        path.move(to: CGPoint(x: r.maxX, y: r.maxY - l))
        path.addLine(to: CGPoint(x: r.maxX, y: r.maxY))
        path.addLine(to: CGPoint(x: r.maxX - l, y: r.maxY))
        // bottom-leading
        path.move(to: CGPoint(x: r.minX + l, y: r.maxY))
        path.addLine(to: CGPoint(x: r.minX, y: r.maxY))
        path.addLine(to: CGPoint(x: r.minX, y: r.maxY - l))
        return path
    }
}

/// Thin chevron drawn as two 1.5pt lines (no SF Symbols).
private struct PoChevron: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: rect.minX, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.midX, y: rect.maxY))
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.minY))
        return path
    }
}

// MARK: - Rules

/// Fading horizontal divider with a centered accent diamond.
struct OrnamentRule: View {
    var body: some View {
        HStack(spacing: 0) {
            line(from: .clear, to: Theme.accentDim.opacity(0.7))
            PoDiamond()
                .fill(Theme.accentDim)
                .frame(width: 5, height: 5)
                .padding(.horizontal, 4.5)
            line(from: Theme.accentDim.opacity(0.7), to: .clear)
        }
        .padding(.vertical, 12)
    }

    private func line(from start: Color, to end: Color) -> some View {
        Rectangle()
            .fill(LinearGradient(colors: [start, end], startPoint: .leading, endPoint: .trailing))
            .frame(height: 1)
            .frame(maxWidth: .infinity)
    }
}

/// Small-caps accent title followed by a diamond and a fading hairline.
struct SectionRule: View {
    let title: String

    init(_ title: String) {
        self.title = title
    }

    var body: some View {
        HStack(spacing: 0) {
            Text(title)
                .font(PoFont.serif(11, .semiBold))
                .tracking(1.2)
                .textCase(.uppercase)
                .foregroundStyle(Theme.accent)
                .fixedSize()
            PoDiamond()
                .fill(Theme.accentDim)
                .frame(width: 4, height: 4)
                .padding(.leading, 6)
            Rectangle()
                .fill(LinearGradient(colors: [Theme.borderSubtle, .clear], startPoint: .leading, endPoint: .trailing))
                .frame(height: 1)
                .frame(maxWidth: .infinity)
                .padding(.leading, 8)
        }
    }
}

// MARK: - Panel & well

private struct PoPanelModifier: ViewModifier {
    func body(content: Content) -> some View {
        content
            .background {
                ZStack {
                    RoundedRectangle(cornerRadius: 3).fill(Theme.surface)
                    // top inner shadow
                    RoundedRectangle(cornerRadius: 3)
                        .stroke(Color.black.opacity(0.55), lineWidth: 3)
                        .offset(y: 1.5)
                        .blur(radius: 3)
                        .clipShape(RoundedRectangle(cornerRadius: 3))
                    // top highlight: 1pt line along the top edge
                    LinearGradient(colors: [Color.white.opacity(0.07), .clear], startPoint: .top, endPoint: .bottom)
                        .frame(height: 1)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    // inner gold hairline
                    RoundedRectangle(cornerRadius: 1.5)
                        .strokeBorder(Theme.accent.opacity(0.10), lineWidth: 0.75)
                        .padding(3.5)
                    // rim
                    RoundedRectangle(cornerRadius: 3).strokeBorder(Theme.border, lineWidth: 1)
                }
                .overlay {
                    // outer dark ring, 1pt outside the rim
                    RoundedRectangle(cornerRadius: 4)
                        .stroke(Color.black.opacity(0.7), lineWidth: 1)
                        .padding(-1)
                }
            }
    }
}

private struct PoWellModifier: ViewModifier {
    func body(content: Content) -> some View {
        content
            .background {
                ZStack {
                    RoundedRectangle(cornerRadius: 2).fill(Theme.well)
                    // top inner shadow
                    RoundedRectangle(cornerRadius: 2)
                        .stroke(Color.black.opacity(0.55), lineWidth: 2)
                        .offset(y: 1)
                        .blur(radius: 2)
                        .clipShape(RoundedRectangle(cornerRadius: 2))
                    RoundedRectangle(cornerRadius: 2).strokeBorder(Theme.borderSubtle, lineWidth: 1)
                }
                .overlay(alignment: .bottom) {
                    Rectangle()
                        .fill(Color.white.opacity(0.05))
                        .frame(height: 1)
                        .padding(.horizontal, 2)
                        .padding(.bottom, 1)
                }
            }
    }
}

extension View {
    /// Beveled framed panel (radius 3, `surface` fill).
    func poPanel() -> some View {
        modifier(PoPanelModifier())
    }

    /// Inset input well (radius 2, `well` fill, subtle rim and inner shadow).
    func poWell() -> some View {
        modifier(PoWellModifier())
    }
}

// MARK: - Buttons

enum PoButtonKind {
    case primary, secondary, quiet, destructive
}

/// Reliquary button. Hover and disabled states are handled internally.
struct PoButtonStyle: ButtonStyle {
    var kind: PoButtonKind = .primary
    var compact: Bool = false

    func makeBody(configuration: Configuration) -> some View {
        PoButtonBody(kind: kind, compact: compact, configuration: configuration)
    }
}

private struct PoButtonBody: View {
    let kind: PoButtonKind
    let compact: Bool
    let configuration: ButtonStyleConfiguration
    @Environment(\.isEnabled) private var isEnabled
    @State private var hovered = false

    var body: some View {
        configuration.label
            .font(PoFont.serif(13.5, .semiBold))
            .foregroundStyle(textColor)
            .padding(.horizontal, compact ? 12 : 16)
            .frame(height: compact ? 28 : 32)
            .background { backgroundView }
            .overlay { rimView }
            .clipShape(RoundedRectangle(cornerRadius: 2))
            .contentShape(RoundedRectangle(cornerRadius: 2))
            .onHover { hovered = $0 }
            .animation(.easeOut(duration: 0.09), value: configuration.isPressed)
            .animation(.easeOut(duration: 0.09), value: hovered)
    }

    @ViewBuilder private var backgroundView: some View {
        switch kind {
        case .primary:
            if isEnabled {
                ZStack {
                    LinearGradient(colors: [Theme.goldFillTop, Theme.goldFillBottom], startPoint: .top, endPoint: .bottom)
                    if configuration.isPressed {
                        Color.black.opacity(0.15)
                        VStack(spacing: 0) {
                            LinearGradient(colors: [Color.black.opacity(0.22), .clear], startPoint: .top, endPoint: .bottom)
                                .frame(height: 10)
                            Spacer(minLength: 0)
                        }
                    } else if hovered {
                        Color.white.opacity(0.08)
                    }
                }
                .overlay(alignment: .top) {
                    Rectangle().fill(Color.white.opacity(0.28)).frame(height: 1).padding(.horizontal, 2)
                }
            } else {
                RoundedRectangle(cornerRadius: 2).fill(Color(hex: "2A231B"))
            }
        case .secondary, .destructive:
            RoundedRectangle(cornerRadius: 2).fill(fillColor)
        case .quiet:
            Color.clear
        }
    }

    @ViewBuilder private var rimView: some View {
        if kind == .quiet {
            if hovered && isEnabled && !configuration.isPressed {
                VStack {
                    Spacer(minLength: 0)
                    Rectangle().fill(Theme.accentBright).frame(height: 1).padding(.horizontal, 8)
                }
            }
        } else {
            RoundedRectangle(cornerRadius: 2).strokeBorder(rimColor, lineWidth: 1)
        }
    }

    private var fillColor: Color {
        guard isEnabled else { return Theme.surfaceHigh }
        switch kind {
        case .secondary:
            if configuration.isPressed { return Theme.accent.opacity(0.14) }
            return hovered ? Theme.accent.opacity(0.08) : Theme.surfaceHigh
        case .destructive:
            if configuration.isPressed { return Theme.danger.opacity(0.16) }
            return hovered ? Theme.danger.opacity(0.10) : Theme.surfaceHigh
        default:
            return .clear
        }
    }

    private var rimColor: Color {
        guard isEnabled else { return Theme.borderSubtle }
        switch kind {
        case .primary: return Theme.goldDeep
        case .secondary: return hovered ? Theme.accent : Theme.accentDim.opacity(0.55)
        case .destructive: return hovered ? Theme.danger : Theme.danger.opacity(0.40)
        case .quiet: return .clear
        }
    }

    private var textColor: Color {
        guard isEnabled else { return Theme.textFaint }
        switch kind {
        case .primary: return Theme.ink
        case .secondary: return hovered ? Theme.accentBright : Theme.accent
        case .quiet: return configuration.isPressed ? Theme.accent : (hovered ? Theme.accentBright : Theme.accentDim)
        case .destructive: return Theme.danger
        }
    }
}

private struct PoHoverFillModifier: ViewModifier {
    let color: Color
    let cornerRadius: CGFloat
    @State private var hovered = false

    func body(content: Content) -> some View {
        content
            .overlay {
                RoundedRectangle(cornerRadius: cornerRadius)
                    .fill(color)
                    .opacity(hovered ? 1 : 0)
                    .allowsHitTesting(false)
            }
            .onHover { hovered = $0 }
            .animation(.easeOut(duration: 0.09), value: hovered)
    }
}

extension View {
    /// Tints the view with `color` while hovered (for borderless buttons, list rows, etc.).
    func poHoverFill(_ color: Color, cornerRadius: CGFloat = 2) -> some View {
        modifier(PoHoverFillModifier(color: color, cornerRadius: cornerRadius))
    }
}

// MARK: - Inputs

/// Single-line text input in the Reliquary well style.
struct PoField: View {
    let title: String
    @Binding var text: String
    var placeholder: String = ""
    var width: CGFloat? = nil
    var isNumeric: Bool = false
    @FocusState private var focused: Bool

    init(_ title: String, text: Binding<String>, placeholder: String = "", width: CGFloat? = nil, isNumeric: Bool = false) {
        self.title = title
        self._text = text
        self.placeholder = placeholder
        self.width = width
        self.isNumeric = isNumeric
    }

    var body: some View {
        field
            .poWell()
            .overlay { focusRim }
            .animation(.easeOut(duration: 0.09), value: focused)
    }

    private var field: some View {
        let input = TextField(
            title,
            text: $text,
            prompt: Text(placeholder.isEmpty ? title : placeholder).foregroundStyle(Theme.textMuted)
        )
        .textFieldStyle(.plain)
        .font(PoFont.sans(12.5))
        .foregroundStyle(Theme.textPrimary)
        .tint(Theme.accent)
        .focused($focused)
        .multilineTextAlignment(isNumeric ? .center : .leading)
        .padding(.horizontal, 8)
        .frame(height: 28)
        .frame(width: width)

        return Group {
            if isNumeric {
                input.monospacedDigit()
            } else {
                input
            }
        }
    }

    @ViewBuilder private var focusRim: some View {
        if focused {
            RoundedRectangle(cornerRadius: 2)
                .strokeBorder(Theme.accent, lineWidth: 1)
                .shadow(color: Theme.accent.opacity(0.16), radius: 3)
        }
    }
}

/// Multi-line text input in the Reliquary well style.
struct PoTextEditor: View {
    @Binding var text: String
    var placeholder: String = ""
    var minHeight: CGFloat = 64
    @FocusState private var focused: Bool

    init(text: Binding<String>, placeholder: String = "", minHeight: CGFloat = 64) {
        self._text = text
        self.placeholder = placeholder
        self.minHeight = minHeight
    }

    var body: some View {
        ZStack(alignment: .topLeading) {
            TextEditor(text: $text)
                .scrollContentBackground(.hidden)
                .font(PoFont.serif(12.5))
                .foregroundStyle(Theme.textPrimary)
                .tint(Theme.accent)
                .focused($focused)
                .padding(.horizontal, 3)
                .frame(height: minHeight)
            if text.isEmpty && !placeholder.isEmpty {
                Text(placeholder)
                    .font(PoFont.serif(12.5))
                    .foregroundStyle(Theme.textMuted)
                    .padding(.leading, 8)
                    .padding(.top, 7)
                    .allowsHitTesting(false)
            }
        }
        .poWell()
        .overlay {
            if focused {
                RoundedRectangle(cornerRadius: 2)
                    .strokeBorder(Theme.accent, lineWidth: 1)
                    .shadow(color: Theme.accent.opacity(0.16), radius: 3)
            }
        }
        .animation(.easeOut(duration: 0.09), value: focused)
    }
}

/// 16×16 checkbox socket visual; the clickable row is built elsewhere.
struct PoCheckboxView: View {
    let isOn: Bool

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 2).fill(Theme.well)
            if isOn {
                RoundedRectangle(cornerRadius: 2)
                    .fill(LinearGradient(colors: [Theme.goldFillTop, Theme.goldFillBottom], startPoint: .top, endPoint: .bottom))
                PoDiamond()
                    .fill(Theme.ink)
                    .frame(width: 6.5, height: 6.5)
            }
        }
        .frame(width: 16, height: 16)
        .overlay {
            RoundedRectangle(cornerRadius: 2)
                .strokeBorder(isOn ? Theme.accent : Theme.bevel.opacity(0.7), lineWidth: 1)
        }
    }
}

// MARK: - Badges & indicators

/// Square tier plaque ("T1"…); renders nothing when tier is nil.
struct PoTierBadge: View {
    let tier: Int?

    init(_ tier: Int?) {
        self.tier = tier
    }

    var body: some View {
        if let tier {
            let color = Theme.tierColors[min(max(tier, 0), Theme.tierColors.count - 1)]
            Text("T\(tier)")
                .font(PoFont.sans(10, .bold))
                .tracking(0.6)
                .foregroundStyle(color)
                .padding(.horizontal, 5)
                .frame(minWidth: 24, minHeight: 18)
                .background(RoundedRectangle(cornerRadius: 2).fill(Theme.well))
                .overlay(RoundedRectangle(cornerRadius: 2).strokeBorder(color.opacity(0.35), lineWidth: 1))
        }
    }
}

/// Rotating diamond outline spinner; static when Reduce Motion is on.
struct PoActivity: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var spinning = false

    var body: some View {
        PoDiamond()
            .stroke(Theme.accent, lineWidth: 1.5)
            .frame(width: 8, height: 8)
            .rotationEffect(.degrees(spinning && !reduceMotion ? 360 : 0))
            .animation(reduceMotion ? nil : .linear(duration: 1.2).repeatForever(autoreverses: false), value: spinning)
            .onAppear { spinning = !reduceMotion }
            .onChange(of: reduceMotion) { _, reduced in spinning = !reduced }
    }
}

// MARK: - Plaque

/// Double-framed plaque container (price plaques, stat blocks). Padding 14 inside.
struct PoPlaque<Content: View>: View {
    var compact: Bool
    var content: () -> Content

    init(compact: Bool = false, @ViewBuilder content: @escaping () -> Content) {
        self.compact = compact
        self.content = content
    }

    var body: some View {
        content()
            .padding(14)
            .background {
                ZStack {
                    RoundedRectangle(cornerRadius: 3)
                        .fill(LinearGradient(colors: [Theme.surfaceHigh, Theme.surface], startPoint: .top, endPoint: .bottom))
                    if !compact {
                        RoundedRectangle(cornerRadius: 1.5)
                            .strokeBorder(Theme.accent.opacity(0.22), lineWidth: 0.75)
                            .padding(4)
                    }
                    RoundedRectangle(cornerRadius: 3)
                        .strokeBorder(Theme.accentDim.opacity(0.7), lineWidth: 1)
                }
            }
            .overlay {
                if !compact {
                    CornerBrackets()
                        .stroke(Theme.accentDim, lineWidth: 1)
                        .padding(4)
                        .allowsHitTesting(false)
                }
            }
    }
}

// MARK: - Tabs

/// Equal-width tab strip with a gold underline + diamond on the selected tab.
struct PoTabs<Tab: Hashable>: View {
    let tabs: [Tab]
    let title: (Tab) -> String
    @Binding var selection: Tab
    var height: CGFloat = 40

    var body: some View {
        HStack(spacing: 0) {
            ForEach(tabs, id: \.self) { tab in
                PoTabItem(title: title(tab), isSelected: selection == tab, height: height) {
                    selection = tab
                }
            }
        }
        .frame(height: height)
        .background(alignment: .bottom) {
            Rectangle().fill(Theme.borderSubtle).frame(height: 1)
        }
        .background(Theme.surfaceHigh)
    }
}

private struct PoTabItem: View {
    let title: String
    let isSelected: Bool
    let height: CGFloat
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(PoFont.serif(11, .semiBold))
                .tracking(1.0)
                .textCase(.uppercase)
                .lineLimit(1)
                .minimumScaleFactor(0.85)
                .foregroundStyle(isSelected ? Theme.accent : (hovered ? Theme.textSecondary : Theme.textMuted))
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .center)
                .overlay(alignment: .bottom) { underline }
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .frame(maxWidth: .infinity)
        .frame(height: height)
        .onHover { hovered = $0 }
        .animation(.easeOut(duration: 0.12), value: isSelected)
        .animation(.easeOut(duration: 0.09), value: hovered)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }

    @ViewBuilder private var underline: some View {
        if isSelected {
            ZStack {
                Rectangle()
                    .fill(LinearGradient(colors: [Theme.accentDim, Theme.accent], startPoint: .leading, endPoint: .trailing))
                    .frame(height: 2)
                    .shadow(color: Theme.accent.opacity(0.35), radius: 4)
                PoDiamond()
                    .fill(Theme.accent)
                    .frame(width: 4, height: 4)
            }
            .padding(.horizontal, 8)
        } else if hovered {
            Rectangle()
                .fill(Theme.borderSubtle)
                .frame(height: 1)
                .padding(.horizontal, 8)
        }
    }
}

// MARK: - Select

/// Single-select dropdown replacing `Picker(.menu)`.
/// shortcut: the dropdown is clipped inside a ScrollView near the bottom of the viewport;
/// lift it to a window-level overlay if a call site needs that.
struct PoSelect<Value: Hashable>: View {
    let options: [Value]
    let title: (Value) -> String
    @Binding var selection: Value
    var accessibilityLabel: String = ""

    @State private var isOpen = false
    @State private var hovered: Value?

    var body: some View {
        control
            .zIndex(isOpen ? 10 : 0)
            .overlay(alignment: .topLeading) {
                if isOpen { popover }
            }
            .background {
                if isOpen { outsideTapCatcher }
            }
    }

    private var control: some View {
        Button {
            setOpen(!isOpen)
        } label: {
            HStack(spacing: 6) {
                Text(title(selection))
                    .font(PoFont.sans(12.5))
                    .foregroundStyle(Theme.textPrimary)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Spacer(minLength: 0)
                PoChevron()
                    .stroke(Theme.accentDim, style: StrokeStyle(lineWidth: 1.5))
                    .frame(width: 8, height: 5)
                    .rotationEffect(.degrees(isOpen ? 180 : 0))
                    .animation(.easeOut(duration: 0.12), value: isOpen)
            }
            .padding(.horizontal, 8)
            .frame(height: 28)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .poWell()
        .accessibilityRepresentation {
            Picker(accessibilityLabel.isEmpty ? "Select" : accessibilityLabel, selection: $selection) {
                ForEach(options, id: \.self) { option in
                    Text(title(option)).tag(option)
                }
            }
            .pickerStyle(.automatic)
        }
    }

    private var popover: some View {
        ZStack(alignment: .topLeading) {
            // Escape closes the dropdown.
            Button("") { setOpen(false) }
                .keyboardShortcut(.cancelAction)
                .frame(width: 0, height: 0)
                .opacity(0)
                .accessibilityHidden(true)
            dropdown
                .offset(y: 32)
                .zIndex(10)
        }
    }

    private var dropdown: some View {
        // Rough char-width estimate (8pt/char) to keep long names like leagues from truncating.
        let widestText = options.map { title($0) }.max(by: { $0.count < $1.count }) ?? ""
        // Each row is fixed 26pt; ScrollView needs an explicit height or it collapses to the 28pt control proposal.
        let listHeight = min(CGFloat(options.count) * 26, 240)
        return ScrollView {
            VStack(spacing: 0) {
                ForEach(options, id: \.self) { option in
                    let selected = option == selection
                    Button {
                        selection = option
                        setOpen(false)
                    } label: {
                        HStack(spacing: 6) {
                            PoDiamond()
                                .fill(selected ? Theme.accent : Color.clear)
                                .frame(width: 4, height: 4)
                            Text(title(option))
                                .font(PoFont.sans(12.5))
                                .foregroundStyle(selected ? Theme.accent : Theme.textPrimary)
                                .lineLimit(1)
                            Spacer(minLength: 0)
                        }
                        .padding(.horizontal, 8)
                        .frame(height: 26)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(hovered == option ? Theme.accent.opacity(0.08) : Color.clear)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .onHover { over in hovered = over ? option : (hovered == option ? nil : hovered) }
                    .accessibilityAddTraits(selected ? .isSelected : [])
                }
            }
        }
        .frame(height: listHeight)
        .frame(minWidth: max(CGFloat(widestText.count) * 8 + 24, 120))
        .background {
            ZStack {
                RoundedRectangle(cornerRadius: 2).fill(Theme.surfaceHigh)
                VStack(spacing: 0) {
                    Rectangle().fill(Theme.bevel.opacity(0.6)).frame(height: 1)
                    Spacer(minLength: 0)
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: 2))
        }
        .overlay {
            RoundedRectangle(cornerRadius: 2).strokeBorder(Theme.borderSubtle, lineWidth: 1)
        }
        .shadow(color: Color.black.opacity(0.5), radius: 8, y: 4)
        .animation(.easeOut(duration: 0.09), value: hovered)
    }

    // Grown well past the control so a click anywhere nearby dismisses the open list.
    // shortcut: reaches 2000pt around the control; an NSEvent click monitor is needed only if a window is ever larger than that.
    private var outsideTapCatcher: some View {
        Color.clear
            .contentShape(Rectangle())
            .onTapGesture { setOpen(false) }
            .padding(-2000)
    }

    private func setOpen(_ open: Bool) {
        withAnimation(.easeOut(duration: 0.12)) { isOpen = open }
    }
}

// MARK: - Modal

private struct PoModalModifier: ViewModifier {
    @Binding var isPresented: Bool
    let title: String
    let message: String
    let confirmLabel: String
    let destructive: Bool
    let onConfirm: () -> Void

    func body(content: Content) -> some View {
        content
            .overlay {
                if isPresented {
                    ZStack {
                        Theme.scrim
                            .ignoresSafeArea()
                            .onTapGesture { isPresented = false }
                        // Escape dismisses.
                        Button("") { isPresented = false }
                            .keyboardShortcut(.cancelAction)
                            .frame(width: 0, height: 0)
                            .opacity(0)
                            .accessibilityHidden(true)
                        card
                            .shadow(color: Color.black.opacity(0.5), radius: 16, y: 8)
                    }
                    .transition(.opacity)
                }
            }
            .animation(.easeOut(duration: 0.12), value: isPresented)
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 14) {
            SectionRule(title)
            if !message.isEmpty {
                Text(message)
                    .font(PoFont.serif(13))
                    .foregroundStyle(Theme.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: 8) {
                Spacer(minLength: 0)
                Button("Cancel") { isPresented = false }
                    .buttonStyle(PoButtonStyle(kind: .secondary, compact: true))
                Button(confirmLabel) {
                    isPresented = false
                    onConfirm()
                }
                .buttonStyle(PoButtonStyle(kind: destructive ? .destructive : .primary, compact: true))
            }
        }
        .padding(18)
        .frame(width: 360)
        .poPanel()
    }
}

extension View {
    /// Confirmation modal over this view (apply at the root of the screen). Escape or scrim tap cancels.
    func poModal(
        isPresented: Binding<Bool>,
        title: String,
        message: String,
        confirmLabel: String,
        destructive: Bool = false,
        onConfirm: @escaping () -> Void
    ) -> some View {
        modifier(PoModalModifier(
            isPresented: isPresented,
            title: title,
            message: message,
            confirmLabel: confirmLabel,
            destructive: destructive,
            onConfirm: onConfirm
        ))
    }
}

// MARK: - Window chrome

/// Hides the traffic-light buttons, makes the window draggable by its background and paints it `abyss`.
struct WindowConfigurator: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView {
        ConfiguringView()
    }

    func updateNSView(_ nsView: NSView, context: Context) {}

    private final class ConfiguringView: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            guard let window else { return }
            window.standardWindowButton(.closeButton)?.isHidden = true
            window.standardWindowButton(.miniaturizeButton)?.isHidden = true
            window.standardWindowButton(.zoomButton)?.isHidden = true
            window.isMovableByWindowBackground = true
            window.backgroundColor = NSColor(Theme.abyss)
        }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
}

// MARK: - Preview

#Preview("Reliquary") {
    VStack(alignment: .leading, spacing: 16) {
        OrnamentRule()
        SectionRule("Actions")
        HStack(spacing: 8) {
            Button("Primary") {}.buttonStyle(PoButtonStyle(kind: .primary))
            Button("Secondary") {}.buttonStyle(PoButtonStyle(kind: .secondary))
            Button("Quiet") {}.buttonStyle(PoButtonStyle(kind: .quiet))
            Button("Delete") {}.buttonStyle(PoButtonStyle(kind: .destructive))
            Button("Disabled") {}.buttonStyle(PoButtonStyle(kind: .primary)).disabled(true)
        }
        HStack(spacing: 10) {
            PoField("League", text: .constant("Standard"), placeholder: "League")
            PoField("Min", text: .constant(""), placeholder: "0", width: 64, isNumeric: true)
            PoCheckboxView(isOn: true)
            PoCheckboxView(isOn: false)
            PoTierBadge(1)
            PoTierBadge(nil)
            PoActivity()
        }
        PoTextEditor(text: .constant(""), placeholder: "Paste item text…")
        PoTabs(tabs: ["Price Check", "Trade", "Craft"], title: { $0 }, selection: .constant("Price Check"))
        PoSelect(options: ["Standard", "Hardcore"], title: { $0 }, selection: .constant("Standard"), accessibilityLabel: "League")
            .frame(width: 180)
        PoPlaque {
            Text("12.5")
                .font(PoFont.serif(24, .semiBold))
                .foregroundStyle(Theme.accentBright)
        }
        .poPanel()
    }
    .padding(24)
    .frame(width: 560)
    .background(Theme.background)
}
