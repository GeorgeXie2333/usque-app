import SwiftUI

/// Design tokens mirroring the upstream Flutter GUI
/// (`apps/usque_gui/lib/core/usque_theme.dart`): ember-orange brand accent
/// on a warm canvas, success green for the connected bezel, teal inbound /
/// violet outbound traffic colours. Values are the upstream hex codes.
enum UsqueTheme {
    static func canvas(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color(hex: 0x0E0E10) : Color(hex: 0xF5F4F1)
    }

    static func card(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color(hex: 0x1A1A1E) : .white
    }

    static func hairline(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color(hex: 0x2A2A2F) : Color(hex: 0xE4E1DA)
    }

    static func ringTrack(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color(hex: 0x35353B) : Color(hex: 0xD8D4CB)
    }

    /// Brand ember: interactive accent.
    static func brand(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color(hex: 0xFFA45C) : Color(hex: 0xC2500C)
    }

    static func brandSoft(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color(hex: 0x2A1A0E) : Color(hex: 0xFFEDDD)
    }

    static func success(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color(hex: 0x4ADE9C) : Color(hex: 0x128257)
    }

    static func caution(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color(hex: 0xF2B24C) : Color(hex: 0xA15C00)
    }

    static func danger(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color(hex: 0xFFB4AB) : Color(hex: 0xB3261E)
    }

    /// Download traffic.
    static func inbound(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color(hex: 0x7FCEE8) : Color(hex: 0x17708C)
    }

    /// Upload traffic.
    static func outbound(_ scheme: ColorScheme) -> Color {
        scheme == .dark ? Color(hex: 0xC4A5FF) : Color(hex: 0x7A4CC9)
    }

    static let cardRadius: CGFloat = 18
    static let controlRadius: CGFloat = 12
}

extension Color {
    init(hex: UInt32) {
        self.init(
            .sRGB,
            red: Double((hex >> 16) & 0xFF) / 255,
            green: Double((hex >> 8) & 0xFF) / 255,
            blue: Double(hex & 0xFF) / 255,
            opacity: 1)
    }
}

/// A card plate in the upstream "instrument panel" style: flat fill,
/// hairline border, 18pt corners.
struct Card<Content: View>: View {
    @Environment(\.colorScheme) private var scheme
    @ViewBuilder var content: Content

    var body: some View {
        content
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(16)
            .background(UsqueTheme.card(scheme),
                        in: RoundedRectangle(cornerRadius: UsqueTheme.cardRadius))
            .overlay {
                RoundedRectangle(cornerRadius: UsqueTheme.cardRadius)
                    .strokeBorder(UsqueTheme.hairline(scheme), lineWidth: 1)
            }
    }
}

/// Small pill label, e.g. the account-type chip.
struct Chip: View {
    @Environment(\.colorScheme) private var scheme
    let icon: String
    let text: String
    var tint: Color?

    var body: some View {
        Label(text, systemImage: icon)
            .font(.caption.weight(.semibold))
            .foregroundStyle(tint ?? UsqueTheme.brand(scheme))
            .padding(.horizontal, 10)
            .padding(.vertical, 5)
            .background(UsqueTheme.brandSoft(scheme), in: Capsule())
    }
}

/// Section heading with an SF Symbol, used on the account tab.
struct SectionHeading: View {
    @Environment(\.colorScheme) private var scheme
    let icon: String
    let title: String

    var body: some View {
        Label(title, systemImage: icon)
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.secondary)
            .textCase(nil)
    }
}
