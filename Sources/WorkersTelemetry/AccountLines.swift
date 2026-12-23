import Foundation

/// O que o cartão mostra de uma conta de IA, já em texto: única fonte da view, da assinatura de recarga e do VoiceOver.
///
///     ✳ Ultra a***@example.com            4      primeira linha: marca, plano, e-mail e as sessões (só o número)
///       5h 28%                         2h10m     limite de 5 h, linha própria (só quando a conta o tem)
///       90%  fable 18%                14h17m     limite principal, o modelo e o tempo até renovar
public struct AccountLines: Equatable, Sendable {
    /// Um limite: rótulo secundário opcional ("5h"), percentual com nível de alerta e o tempo até renovar.
    public struct Limit: Equatable, Sendable {
        public var label: String?
        public var percent: String
        public var level: QuotaLevel
        /// "14h17m" (detalhado) e "14h" (só a primeira unidade, para a forma curta e para a falta de largura).
        public var time: String?
        public var shortTime: String?
        /// Como o VoiceOver diz o rótulo ("créditos", "5h").
        public var spokenLabel: String?
    }

    /// O limite do modelo e o bônus do Kiro, na linha principal. `time` só existe quando a renovação difere da principal.
    public struct Inline: Equatable, Sendable {
        public var label: String
        public var percent: String
        public var level: QuotaLevel
        public var time: String?
        /// Letra inicial, para a forma curta ("f 18%").
        public var initial: String { String(label.prefix(1)) }
    }

    public var sessions: Int?
    /// Limite de 5 h (ou `princ`), na linha própria que vem antes da principal.
    public var five: Limit?
    public var main: Limit?
    public var model: Inline?
    public var bonus: Inline?

    public var hasFive: Bool { five != nil }
    /// Só o número ("4"); zero ou ausente não mostra nada.
    public var sessionsText: String? { sessions.flatMap { $0 > 0 ? "\($0)" : nil } }
    public var sessionsSpoken: String? { WorkerFormat.sessionsSpoken(sessions) }

    /// Forma curta do limite de 5 h numa linha com o principal: "28%·2h".
    public var shortFiveText: String? { five.map { $0.percent + ($0.shortTime.map { "·\($0)" } ?? "") } }

    /// Tudo o que as linhas de limite dizem, para o VoiceOver ("5h 28%·2h10m, créditos 6%·8d9h, bônus 30%").
    public var spoken: String {
        func limit(_ l: Limit) -> String { ((l.spokenLabel ?? l.label).map { "\($0) " } ?? "") + l.percent + (l.time.map { "·\($0)" } ?? "") }
        func inline(_ i: Inline) -> String { "\(i.label) \(i.percent)" + (i.time.map { "·\($0)" } ?? "") }
        return ([five.map(limit), main.map(limit), model.map(inline), bonus.map(inline)]).compactMap { $0 }.joined(separator: ", ")
    }

    /// Entra na assinatura de recarga: qualquer campo que a tela mostre muda o texto.
    public var signature: String {
        func limit(_ l: Limit?) -> String { l.map { "\($0.label ?? "")/\($0.percent)/\($0.level)/\($0.time ?? "-")/\($0.shortTime ?? "-")" } ?? "-" }
        func inline(_ i: Inline?) -> String { i.map { "\($0.label)/\($0.percent)/\($0.level)/\($0.time ?? "-")" } ?? "-" }
        return "\(sessionsText ?? "-")|\(limit(five))|\(limit(main))|\(inline(model))|\(inline(bonus))"
    }
}

extension WorkerFormat {
    /// Renovações dentro desta tolerância contam como a mesma.
    static let sameResetTolerance: Double = 60

    /// Primeira unidade de um tempo detalhado ("14h17m" → "14h").
    public static func firstUnit(_ time: String) -> String {
        var result = ""
        for ch in time {
            result.append(ch)
            if ch.isLetter { break }
        }
        return result
    }

    /// As linhas de uma conta. Limite principal: o semanal; sem ele, os créditos ou a única janela; a janela da posição de sessão
    /// (5 h, ou `princ`) fica na linha própria antes dele. Sem semanal, a única janela de 5 h vira a principal com o rótulo "5h".
    /// Sem janela da conta, `main` é nil e a view mostra o erro ou "—".
    public static func accountLines(_ account: WorkerReading.Account, now: Date) -> AccountLines {
        typealias QuotaWindow = WorkerReading.QuotaWindow
        func limit(_ w: WorkerReading.QuotaWindow, label: String?, spoken: String? = nil) -> AccountLines.Limit {
            let time = remaining(reset: w.reset, now: now, detailed: true)
            return .init(label: label, percent: quotaPercent(w.uso), level: QuotaLevel(percent: w.uso), time: time,
                         shortTime: time.map(firstUnit), spokenLabel: spoken)
        }
        func inline(_ label: String, _ w: QuotaWindow, against main: QuotaWindow?) -> AccountLines.Inline {
            var time: String?
            if let reset = valid(w.reset), !(valid(main?.reset).map { abs($0 - reset) <= sameResetTolerance } ?? false) {
                time = remaining(reset: reset, now: now)
            }
            return .init(label: label, percent: quotaPercent(w.uso), level: QuotaLevel(percent: w.uso), time: time)
        }
        var lines = AccountLines()
        lines.sessions = account.sessoes
        let own = account.accountWindows
        var slots: [Int: QuotaWindow] = [:]
        for w in own { if let slot = accountSlot(w), slots[slot] == nil { slots[slot] = w } }
        var mainWindow: QuotaWindow?
        if !slots.isEmpty {
            if let weekly = slots[1] {
                mainWindow = weekly
                lines.main = limit(weekly, label: nil)
                if let lead = slots[0] { lines.five = limit(lead, label: windowLabel(lead) == "5h" ? "5h" : nil) }
            } else if let lead = slots[0] {
                mainWindow = lead
                lines.main = limit(lead, label: windowLabel(lead) == "5h" ? "5h" : nil)
            }
        } else if let first = own.first(where: { $0.id?.lowercased() == "credits" }) ?? own.first {
            mainWindow = first
            let isCredits = first.id?.lowercased() == "credits"
            lines.main = limit(first, label: isCredits ? nil : windowLabel(first), spoken: isCredits ? "créditos" : nil)
            if let other = own.first(where: { $0 != first }) { lines.bonus = inline(windowLabel(other), other, against: first) }
        }
        if let model = account.modelWindows.filter({ $0.uso != nil }).sorted(by: { ($0.uso ?? 0, $1.id ?? "") > ($1.uso ?? 0, $0.id ?? "") }).first {
            lines.model = inline(WorkerReading.Account.modelLabel(model), model, against: mainWindow)
        }
        return lines
    }
}
