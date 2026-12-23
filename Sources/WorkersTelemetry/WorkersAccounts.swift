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
