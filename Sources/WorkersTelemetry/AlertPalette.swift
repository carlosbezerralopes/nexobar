import Foundation

/// Cores dos textos de alerta no fundo claro (laranja e vermelho escuros) e a conta de contraste que as valida.
/// No escuro e em bolinhas, barras, bordas e ícones valem as cores vivas do sistema; a extensão mapeia por papel e modo.
public enum AlertPalette {
    public struct RGB: Equatable, Sendable {
        public var r: Int, g: Int, b: Int
        public init(_ r: Int, _ g: Int, _ b: Int) { self.r = r; self.g = g; self.b = b }

        /// Luminância relativa (WCAG 2.x).
        public var luminance: Double {
            func channel(_ v: Int) -> Double {
                let c = Double(v) / 255
                return c <= 0.03928 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4)
            }
            return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
        }

        public func contrast(with other: RGB) -> Double {
            let a = luminance, b = other.luminance
            return (max(a, b) + 0.05) / (min(a, b) + 0.05)
        }
    }

    /// `#B05200` e `#C21A1A`: texto laranja e vermelho no modo claro.
    public static let orangeText = RGB(0xB0, 0x52, 0x00)
    public static let redText = RGB(0xC2, 0x1A, 0x1A)
    /// Fundo claro de referência do cartão: o pixel do cartão claro medido nas prévias do `ImageRenderer` (`#F5F5F5`, o
    /// preenchimento do cartão sobre `#EDEDED`). O fundo real do WidgetKit (`.fill.tertiary`) não foi medido. O laranja dá
    /// 4,75:1 ali e perde o 4,5:1 sobre cinzas mais escuros que `#EFEFEF`; o vermelho tem folga.
    public static let lightCard = RGB(0xF5, 0xF5, 0xF5)
    public static let minimumContrast = 4.5
}
