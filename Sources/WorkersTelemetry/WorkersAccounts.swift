import CryptoKit
import Foundation

/// Identidade de conta, igual ao contrato (`crates/nexobar-contrato/src/conta.rs`); os vetores de
/// `fixtures/telemetria/vetor-chave-mascara.json` valem para esta implementação.
public enum AccountIdentity {
    /// E-mail mascarado: primeiro caractere, `***` e o texto a partir do `@`. Sem `@`, ou com `@` na posição 0, dá nil.
    public static func maskEmail(_ email: String) -> String? {
        guard let at = email.firstIndex(of: "@"), at != email.startIndex, let first = email.first else { return nil }
        return "\(first)***\(email[at...])"
    }

    /// Texto que entra no SHA-256: `(accountUuid ou "email:" + e-mail em minúsculas) + "|" + (organizationUuid ou "")`.
    public static func keyInput(accountUUID: String?, organizationUUID: String?, email: String? = nil) -> String {
        let org = organizationUUID.flatMap { $0.isEmpty ? nil : $0 } ?? ""
        if let uuid = accountUUID, !uuid.isEmpty { return "\(uuid)|\(org)" }
        return "email:\(email.flatMap { $0.isEmpty ? nil : $0 }?.lowercased() ?? "")|\(org)"
    }

    /// `chave` da conta: 16 hexadecimais minúsculos do início do SHA-256 da entrada.
    public static func key(accountUUID: String?, organizationUUID: String?, email: String? = nil) -> String {
        let digest = SHA256.hash(data: Data(keyInput(accountUUID: accountUUID, organizationUUID: organizationUUID, email: email).utf8))
        return digest.prefix(8).map { String(format: "%02x", $0) }.joined()
    }
}

extension WorkerReading.Account {
    /// Nome que o próprio Codex exibe: `prolite` é "Pro 100", `pro` é "Pro 200" e `promax` é "Pro 500". Sem diferenciar
    /// maiúsculas e aceitando `pro_lite`, `pro-lite` e "Pro Lite". Outro plano: nil.
    public static func codexPlanName(_ raw: String) -> String? {
        switch raw.lowercased().filter({ !" _-".contains($0) }) {
        case "prolite": return "Pro 100"
        case "pro": return "Pro 200"
        case "promax": return "Pro 500"
        default: return nil
        }
    }

    /// Janela por modelo: `escopo` "modelo", ou id `weekly_<modelo>` (o `weekly_all` é da conta). Só Claude e Codex têm; Kiro e
    /// Antigravity ficam como estão.
    public func isModelWindow(_ w: WorkerReading.QuotaWindow) -> Bool {
        guard let cliente, ["claude", "codex"].contains(cliente) else { return false }
        if w.escopo == "modelo" { return true }
        guard let id = w.id?.lowercased() else { return false }
        return id.hasPrefix("weekly_") && id != "weekly_all"
    }
    /// Janelas da conta, sem as de modelo.
    public var accountWindows: [WorkerReading.QuotaWindow] { janelas.filter { !isModelWindow($0) } }
    public var modelWindows: [WorkerReading.QuotaWindow] { janelas.filter(isModelWindow) }

    /// Nome curto do modelo, em minúsculas: o id sem `weekly_`; sem id, o nome.
    static func modelLabel(_ w: WorkerReading.QuotaWindow) -> String {
        if let id = w.id?.lowercased(), id.hasPrefix("weekly_"), id.count > 7 { return String(id.dropFirst(7)) }
        return (w.nome ?? w.id ?? WorkerFormat.missing).lowercased()
    }

    /// Leitura que a conta do Desktop herda de outra máquina com a mesma `chave`: entre as que têm a cota geral, a mais recente;
    /// sem nenhuma com ela, a mais recente de todas.
    public static func preferredPeer(_ peers: [WorkerReading.Account]) -> WorkerReading.Account? {
        func newest(_ list: [WorkerReading.Account]) -> WorkerReading.Account? { list.max { ($0.lido ?? 0) < ($1.lido ?? 0) } }
        return newest(peers.filter { $0.accountWindows.contains { $0.uso != nil } }) ?? newest(peers)
    }

    /// Posições das contas a mais do mesmo cliente (a segunda e as seguintes).
    public static func extraIndices(_ list: [WorkerReading.Account]) -> [Int] {
        list.indices.filter { index in list[..<index].contains { $0.cliente == list[index].cliente } }
    }

    /// Variantes da lista, da cheia à vazia, para o cartão sem altura: sai uma conta por vez, as contas a mais primeiro (da última
    /// para a primeira) e depois as demais, do fim para o começo. Sem contas a mais, é o mesmo que cortar o fim da lista.
    public static func dropVariants(_ list: [WorkerReading.Account]) -> [[WorkerReading.Account]] {
        let extra = extraIndices(list)
        let dropOrder = extra.reversed() + list.indices.filter { !extra.contains($0) }.reversed()
        return (0...list.count).map { dropped in
            let gone = Set(dropOrder.prefix(dropped))
            return list.indices.filter { !gone.contains($0) }.map { list[$0] }
        }
    }
}

/// Uma forma de desenhar a seção de contas: as contas que ficam, se as sem e-mail vão numa linha só, o espaço entre as contas e
/// se o limite de 5 h divide a linha com o principal.
public struct AccountFit: Equatable, Sendable {
    public var accounts: [WorkerReading.Account]
    public var compact: Bool
    /// Quantas contas saíram da lista cheia (`dropVariants`).
    public var dropped: Int
    /// Espaço entre as contas, em pt: 2, depois 1 e 0.
    public var spacing: Double = 2
    /// Forma curta: as contas com 5 h ficam numa linha só ("28%·2h  90%  f 18%", tempo "14h" à direita).
    public var shortFiveHour = false
    public init(accounts: [WorkerReading.Account], compact: Bool, dropped: Int, spacing: Double = 2, shortFiveHour: Bool = false) {
        self.accounts = accounts; self.compact = compact; self.dropped = dropped; self.spacing = spacing; self.shortFiveHour = shortFiveHour
    }
    /// Linhas por conta na forma de duas linhas: 2 (primeira e principal), 3 com a de 5 h própria, 2 na forma curta.
    public var lineCount: Int {
        accounts.reduce(0) { total, account in
            if compact && (account.conta == nil || account.plano == nil) { return total + 1 }
            return total + 2 + (WorkerFormat.accountHasFiveHourLine(account) && !shortFiveHour ? 1 : 0)
        }
    }
}

extension WorkerFormat {
    /// A conta tem o limite de 5 h na linha própria (independe do relógio).
    public static func accountHasFiveHourLine(_ account: WorkerReading.Account) -> Bool {
        accountLines(account, now: Date(timeIntervalSince1970: 0)).hasFive
    }
}

extension WorkerReading.Account {
    /// Formas que o cartão tenta, da que mostra mais para a que mostra menos; o `ViewThatFits` fica com a primeira que cabe:
    ///   a. completo, 2 pt entre as contas;
    ///   b. completo, com o espaço entre as contas em 1 e em 0;
    ///   c. forma curta: as contas com 5 h numa linha só (só existe se alguma conta a tem);
    ///   d. a forma compacta (conta sem e-mail ou sem plano em uma linha) e depois contas a menos (`dropVariants`); as contas com 5 h
    ///      seguem na forma curta, para a altura nunca crescer de uma forma para a seguinte.
    /// Nenhum limite some antes do passo d. A altura de cada forma decresce: `AccountFit.lineCount` e `spacing`.
    /// `extras` nil: todas as formas. `false`: a base, sem as contas a mais. `true`: as que acrescentam contas a mais (vazio se não há).
    public static func fitVariants(_ list: [WorkerReading.Account], extras: Bool? = nil) -> [AccountFit] {
        let drops = dropVariants(list), extraCount = extraIndices(list).count
        func hasFive(_ dropped: Int) -> Bool { drops[dropped].contains(where: WorkerFormat.accountHasFiveHourLine) }
        func full(_ dropped: Int) -> [AccountFit] {
            var result = [2.0, 1.0, 0.0].map { AccountFit(accounts: drops[dropped], compact: false, dropped: dropped, spacing: $0) }
            if hasFive(dropped) { result.append(AccountFit(accounts: drops[dropped], compact: false, dropped: dropped, spacing: 0, shortFiveHour: true)) }
            return result
        }
        func compact(_ dropped: Int) -> AccountFit {
            AccountFit(accounts: drops[dropped], compact: true, dropped: dropped, spacing: 0, shortFiveHour: hasFive(dropped))
        }
        if extras == true {
            guard extraCount > 0 else { return [] }
            var result = full(0)
            for dropped in drops.indices where dropped < extraCount { result.append(compact(dropped)) }
            return result
        }
        let first = extras == false ? extraCount : 0
        var result = full(first)
        for dropped in drops.indices {
            if extras == false && dropped < extraCount { continue }
            result.append(compact(dropped))
        }
        return result
    }
}
