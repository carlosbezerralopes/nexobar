import SwiftUI
import WorkersTelemetry

/// Laranja e vermelho dos três widgets, num lugar só. **Texto** de alerta: no claro, as cores escuras de
/// `AlertPalette` com peso `medium`; no escuro, as vivas de hoje e o peso de sempre. **Preenchimento** (bolinha,
/// barra, borda, ícone): sempre as vivas.
enum AlertLevel { case orange, red }

enum AlertStyle {
    static func fill(_ level: AlertLevel) -> Color { level == .red ? .red : .orange }

    static func text(_ level: AlertLevel, _ scheme: ColorScheme) -> Color {
        if scheme == .dark { return fill(level) }
        let c = level == .red ? AlertPalette.redText : AlertPalette.orangeText
        return Color(red: Double(c.r) / 255, green: Double(c.g) / 255, blue: Double(c.b) / 255)
    }

    /// `nil` no escuro: a view fica como estava. O peso só sobe onde o texto era `regular`.
    static func weight(_ scheme: ColorScheme) -> Font.Weight? { scheme == .dark ? nil : .medium }
}
