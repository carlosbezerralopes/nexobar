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

/// Uma forma de desenhar a seção de contas: as contas que ficam e se as sem e-mail vão numa linha só.
public struct AccountFit: Equatable, Sendable {
    public var accounts: [WorkerReading.Account]
    public var compact: Bool
    /// Quantas contas saíram da lista cheia (`dropVariants`).
    public var dropped: Int
    /// Mostra a linha da cota do modelo, abaixo da cota da conta. Só na forma de duas linhas, e a primeira a ceder.
    public var models = false
    public init(accounts: [WorkerReading.Account], compact: Bool, dropped: Int, models: Bool = false) {
        self.accounts = accounts; self.compact = compact; self.dropped = dropped; self.models = models
    }
}

extension WorkerReading.Account {
    /// Formas que o cartão tenta, da que mostra mais para a que mostra menos: tudo em duas linhas por conta, com a linha do modelo;
    /// sem ela; depois a forma compacta (conta sem e-mail em uma linha) com todas as contas, sem as contas a mais, e assim por
    /// diante. A linha do modelo cede antes de tudo e nunca vai na forma compacta.
    /// `extras` nil: todas as formas. `false`: a base, sem conta a mais e sem linha de modelo. `true`: as que acrescentam algo à
    /// base, isto é, com contas a mais e/ou com a linha do modelo (vazio se não há nem uma nem outra).
    public static func fitVariants(_ list: [WorkerReading.Account], extras: Bool? = nil) -> [AccountFit] {
        let drops = dropVariants(list), extraCount = extraIndices(list).count
        let hasModels = list.contains { account in account.modelWindows.contains { $0.uso != nil } }
        func fit(_ dropped: Int, compact: Bool, models: Bool = false) -> AccountFit {
            AccountFit(accounts: drops[dropped], compact: compact, dropped: dropped, models: models)
        }
        if extras == true {
            var result: [AccountFit] = []
            if hasModels { result.append(fit(0, compact: false, models: true)) }
            if extraCount > 0 {
                result.append(fit(0, compact: false))
                for dropped in drops.indices where dropped < extraCount { result.append(fit(dropped, compact: true)) }
            }
            return result
        }
        let first = extras == false ? extraCount : 0
        var result: [AccountFit] = []
        if extras == nil && hasModels { result.append(fit(first, compact: false, models: true)) }
        result.append(fit(first, compact: false))
        for dropped in drops.indices {
            if extras == false && dropped < extraCount { continue }
            result.append(fit(dropped, compact: true))
        }
        return result
    }
}
