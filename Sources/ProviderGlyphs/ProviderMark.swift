import CoreGraphics
import SwiftUI

public extension ProviderOutlines {
    /// Contorno de cada cliente de IA pelo id da barra (`IndicatorID.rawValue`) e do bloco `ia`. Mapeamento único para o app,
    /// o widget e o gerador do Windows (`windows/scripts/generate-provider-icons.py`). O Codex usa a marca da OpenAI.
    static func loops(for client: String) -> [[CGPoint]]? {
        switch client {
        case "claude": return ProviderOutlines.claude
        case "codex": return ProviderOutlines.openai
        case "kiro": return ProviderOutlines.kiro
        case "cursor": return ProviderOutlines.cursor
        case "grok": return ProviderOutlines.grok
        case "copilot": return ProviderOutlines.copilot
        case "opencode": return ProviderOutlines.opencode
        case "antigravity": return ProviderOutlines.antigravity
        case "glm": return ProviderOutlines.glm
        default: return nil
        }
    }
}

/// Marca do provedor como forma SwiftUI: coordenadas unitárias com y para baixo, preenchimento par-ímpar como na barra.
/// Preencha com `.fill(style: FillStyle(eoFill: true))`.
public struct ProviderMarkShape: Shape {
    public var loops: [[CGPoint]]
    public init(loops: [[CGPoint]]) { self.loops = loops }

    public func path(in rect: CGRect) -> Path {
        var path = Path()
        for loop in loops {
            guard let first = loop.first else { continue }
            func point(_ p: CGPoint) -> CGPoint { CGPoint(x: rect.minX + p.x * rect.width, y: rect.minY + p.y * rect.height) }
            path.move(to: point(first))
            for p in loop.dropFirst() { path.addLine(to: point(p)) }
            path.closeSubpath()
        }
        return path
    }
}
