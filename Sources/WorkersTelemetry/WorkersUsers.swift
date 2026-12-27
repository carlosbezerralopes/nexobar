import Foundation

/// Blocos opcionais `usuarios` e `volumes` da leitura. Decodificação tolerante: tipo trocado vira ausente e nunca derruba o
/// resto da leitura; item sem `nome` é descartado.
extension WorkerReading {
    /// Uso por pessoa. `cpu` é % da máquina inteira; `ram_mb` em MiB; taxas de disco em bytes/s; as médias cobrem `janela_s`.
    public struct Usuarios: Codable, Equatable, Sendable {
        public var v: Int?
        public var janela_s: Double?
        public var itens: [UserUsage]
        public init(v: Int? = 1, janela_s: Double? = nil, itens: [UserUsage] = []) { self.v = v; self.janela_s = janela_s; self.itens = itens }
    }

    public struct UserUsage: Codable, Equatable, Sendable {
        public var nome: String
        /// `pessoa`, `conteineres` ou `sistema`; outro valor é mantido e tratado como pessoa na exibição.
        public var tipo: String?
        public var cpu: Double?; public var ram_mb: Double?; public var leitura_bs: Double?; public var escrita_bs: Double?
        /// `true` no ambiente parado da pessoa (valores zerados). Só o booleano `true` conta; ausente ou de outro tipo é ativa.
        public var parado: Bool?
        /// Última mensagem da pessoa a um agente e último momento em que um turno de agente dela trabalhou (epoch em segundos).
        /// Ausente é "não se sabe"; zero, negativo e infinito são descartados na leitura. O limite do futuro depende do instante
        /// de exibição e fica em `UserActivity.valid`.
        public var prompt_ts: Double?; public var agente_ts: Double?
        /// `true` com um turno de agente aberto agora. Só o booleano `true` conta.
        public var agente_rodando: Bool?
        /// `true` na pessoa que o widget mostra sempre em primeiro. Só o booleano `true` conta; com mais de uma, vale a primeira.
        public var fixo: Bool?
        /// Espaço ocupado pela pessoa e limite aplicado pelo sistema de arquivos, em bytes. `disco_ts` é o instante da medição
        /// (epoch em segundos). A cota e o instante só existem com `disco_usado`; contêineres e sistema não têm espaço.
        public var disco_usado: Int?; public var disco_cota: Int?; public var disco_ts: Int?
        public init(nome: String, tipo: String? = "pessoa", cpu: Double? = nil, ram_mb: Double? = nil, leitura_bs: Double? = nil, escrita_bs: Double? = nil, parado: Bool? = nil,
                    prompt_ts: Double? = nil, agente_ts: Double? = nil, agente_rodando: Bool? = nil, fixo: Bool? = nil,
                    disco_usado: Int? = nil, disco_cota: Int? = nil, disco_ts: Int? = nil) {
            self.nome = nome; self.tipo = tipo; self.cpu = cpu; self.ram_mb = ram_mb; self.leitura_bs = leitura_bs; self.escrita_bs = escrita_bs; self.parado = parado
            self.prompt_ts = prompt_ts; self.agente_ts = agente_ts; self.agente_rodando = agente_rodando; self.fixo = fixo
            self.disco_usado = disco_usado; self.disco_cota = disco_cota; self.disco_ts = disco_ts
        }
        /// A leitura traz algum dos três campos de atividade da pessoa.
        public var hasActivityFields: Bool { prompt_ts != nil || agente_ts != nil || agente_rodando == true }
        /// Pessoa com o ambiente parado: aparece depois das ativas, sem números. Contêineres e sistema nunca ficam parados.
        public var isParked: Bool { parado == true && !isSecondary }
        /// Contêineres e processos do sistema aparecem em cor secundária.
        public var isSecondary: Bool { tipo == "conteineres" || tipo == "sistema" }
    }

    /// GB e TB em base 1024³, como `ssd.livre_gb`; `uso` é o % ocupado.
    public struct Volume: Codable, Equatable, Sendable {
        public var nome: String
        public var total_gb: Double?; public var livre_gb: Double?; public var uso: Double?
        /// Opcionais de um PC com vários volumes: marca do volume do sistema, id do disco em `discos[]` e a atividade e as taxas do volume.
        public var sistema: Bool?; public var disco: String?
        public var ativo: Double?; public var leitura_bs: Double?; public var escrita_bs: Double?
        public init(nome: String, total_gb: Double? = nil, livre_gb: Double? = nil, uso: Double? = nil, sistema: Bool? = nil, disco: String? = nil,
                    ativo: Double? = nil, leitura_bs: Double? = nil, escrita_bs: Double? = nil) {
            self.nome = nome; self.total_gb = total_gb; self.livre_gb = livre_gb; self.uso = uso
            self.sistema = sistema; self.disco = disco; self.ativo = ativo; self.leitura_bs = leitura_bs; self.escrita_bs = escrita_bs
        }
        /// % ocupado: o `uso` publicado ou, sem ele, o calculado do total e do livre.
        public var usedPercent: Double? {
            if let uso = WorkerFormat.valid(uso) { return uso }
            guard let total = WorkerFormat.valid(total_gb), total > 0, let free = WorkerFormat.valid(livre_gb), free <= total else { return nil }
            return (total - free) / total * 100
        }
    }

    /// Contêiner do servidor de arquivos (`conteineres[]` da raiz): nome, CPU (%) e memória (MiB).
    public struct Container: Codable, Equatable, Sendable {
        public var nome: String
        public var cpu: Double?; public var ram_mb: Double?
        public init(nome: String, cpu: Double? = nil, ram_mb: Double? = nil) { self.nome = nome; self.cpu = cpu; self.ram_mb = ram_mb }
    }

    /// Disco físico (`discos[]` da leitura): só o que o cartão usa, o id (`disk:0`) e a temperatura.
    public struct Disco: Equatable, Sendable, Encodable {
        public var id: String?; public var temp: Double?
        public init(id: String? = nil, temp: Double? = nil) { self.id = id; self.temp = temp }
    }

    enum CodingKeys: String, CodingKey {
        case v, host, ts, hora, recebido, cpu, ram, ssd, gpu, ventoinhas_rpm, perfil, top_cpu, claude_sessoes, uptime_s, fila, ia, usuarios, volumes, discos, conteineres
    }

    /// Os campos antigos decodificam como antes (tipo trocado rejeita a leitura); os dois blocos novos nunca rejeitam.
    public init(from decoder: Decoder) throws {
        self.init()
        let c = try decoder.container(keyedBy: CodingKeys.self)
        v = try c.decodeIfPresent(Int.self, forKey: .v)
        host = try c.decodeIfPresent(String.self, forKey: .host)
        ts = try c.decodeIfPresent(Double.self, forKey: .ts)
        hora = try c.decodeIfPresent(String.self, forKey: .hora)
        recebido = try c.decodeIfPresent(Double.self, forKey: .recebido)
        cpu = try c.decodeIfPresent(CPU.self, forKey: .cpu)
        ram = try c.decodeIfPresent(RAM.self, forKey: .ram)
        ssd = try c.decodeIfPresent(SSD.self, forKey: .ssd)
        gpu = try c.decodeIfPresent(GPU.self, forKey: .gpu)
        ventoinhas_rpm = try c.decodeIfPresent([Double].self, forKey: .ventoinhas_rpm)
        perfil = try c.decodeIfPresent(String.self, forKey: .perfil)
        top_cpu = try c.decodeIfPresent([Process].self, forKey: .top_cpu)
        claude_sessoes = try c.decodeIfPresent(Int.self, forKey: .claude_sessoes)
        uptime_s = try c.decodeIfPresent(Double.self, forKey: .uptime_s)
        fila = try c.decodeIfPresent(Fila.self, forKey: .fila)
        ia = try c.decodeIfPresent(IA.self, forKey: .ia)
        usuarios = (try? c.decodeIfPresent(Usuarios.self, forKey: .usuarios)) ?? nil
        let list = ((try? c.decodeIfPresent([Lenient<Volume>].self, forKey: .volumes)) ?? nil)?.compactMap(\.value) ?? []
        volumes = list.isEmpty ? nil : list
        discos = ((try? c.decodeIfPresent([Lenient<Disco>].self, forKey: .discos)) ?? nil)?.compactMap(\.value)
        let containers = ((try? c.decodeIfPresent([Lenient<Container>].self, forKey: .conteineres)) ?? nil)?.compactMap(\.value) ?? []
        conteineres = containers.isEmpty ? nil : containers
    }
}

extension WorkerReading.Usuarios {
    private enum CodingKeys: String, CodingKey { case v, janela_s, itens }
    /// Lança quando o valor não é um objeto ou `itens` não é lista: o `try?` do chamador vira ausente.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        v = (try? c.decodeIfPresent(Int.self, forKey: .v)) ?? nil
        janela_s = ((try? c.decodeIfPresent(Double.self, forKey: .janela_s)) ?? nil).flatMap { $0.isFinite && $0 > 0 ? $0 : nil }
        itens = try c.decode([Lenient<WorkerReading.UserUsage>].self, forKey: .itens).compactMap(\.value)
    }
}

extension WorkerReading.UserUsage {
    private enum CodingKeys: String, CodingKey { case nome, tipo, cpu, ram_mb, leitura_bs, escrita_bs, parado, prompt_ts, agente_ts, agente_rodando, fixo, disco_usado, disco_cota, disco_ts }
    /// Lança sem `nome`: o item some. Número negativo, infinito ou de outro tipo vira ausente (nunca zero).
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let name = try c.decode(String.self, forKey: .nome).trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { throw DecodingError.dataCorruptedError(forKey: .nome, in: c, debugDescription: "nome vazio") }
        func number(_ key: CodingKeys) -> Double? { WorkerFormat.valid((try? c.decodeIfPresent(Double.self, forKey: key)) ?? nil) }
        func stamp(_ key: CodingKeys) -> Double? { number(key).flatMap { $0 > 0 ? $0 : nil } }
        func trueOnly(_ key: CodingKeys) -> Bool? { ((try? c.decodeIfPresent(Bool.self, forKey: key)) ?? nil) == true ? true : nil }
        func integer(_ key: CodingKeys, min: Int) -> Int? { ((try? c.decodeIfPresent(Int.self, forKey: key)) ?? nil).flatMap { $0 >= min ? $0 : nil } }
        self.init(nome: name, tipo: ((try? c.decodeIfPresent(String.self, forKey: .tipo)) ?? nil)?.lowercased().nonEmpty,
                  cpu: number(.cpu), ram_mb: number(.ram_mb), leitura_bs: number(.leitura_bs), escrita_bs: number(.escrita_bs),
                  parado: (try? c.decodeIfPresent(Bool.self, forKey: .parado)) ?? nil,
                  prompt_ts: stamp(.prompt_ts), agente_ts: stamp(.agente_ts),
                  agente_rodando: trueOnly(.agente_rodando), fixo: trueOnly(.fixo))
        // Único ponto que lê os três nomes do bloco.
        if !isSecondary, let used = integer(.disco_usado, min: 0) {
            disco_usado = used; disco_cota = integer(.disco_cota, min: 1); disco_ts = integer(.disco_ts, min: 1)
        }
    }
}

extension WorkerReading.Container {
    private enum CodingKeys: String, CodingKey { case nome, cpu, ram_mb }
    /// Lança sem `nome`: o item some. Número negativo, infinito ou de outro tipo vira ausente (nunca zero).
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let name = try c.decode(String.self, forKey: .nome).trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { throw DecodingError.dataCorruptedError(forKey: .nome, in: c, debugDescription: "nome vazio") }
        self.init(nome: name, cpu: WorkerFormat.valid((try? c.decodeIfPresent(Double.self, forKey: .cpu)) ?? nil),
                  ram_mb: WorkerFormat.valid((try? c.decodeIfPresent(Double.self, forKey: .ram_mb)) ?? nil))
    }
}

extension WorkerReading.Volume {
    private enum CodingKeys: String, CodingKey { case nome, total_gb, livre_gb, uso, sistema, disco, ativo, leitura_bs, escrita_bs }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let name = try c.decode(String.self, forKey: .nome).trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { throw DecodingError.dataCorruptedError(forKey: .nome, in: c, debugDescription: "nome vazio") }
        func number(_ key: CodingKeys) -> Double? { WorkerFormat.valid((try? c.decodeIfPresent(Double.self, forKey: key)) ?? nil) }
        self.init(nome: name, total_gb: number(.total_gb), livre_gb: number(.livre_gb), uso: number(.uso),
                  sistema: (try? c.decodeIfPresent(Bool.self, forKey: .sistema)) ?? nil, disco: ((try? c.decodeIfPresent(String.self, forKey: .disco)) ?? nil)?.nonEmpty,
                  ativo: number(.ativo), leitura_bs: number(.leitura_bs), escrita_bs: number(.escrita_bs))
    }
}

/// Ranking dos usuários por recurso. Valor ausente (`null`) não é zero: o item fica fora daquela lista.
public enum UserRanking {
    public enum Metric: String, CaseIterable, Sendable { case cpu, memory, disk }
    public struct Entry: Equatable, Sendable {
        public var item: WorkerReading.UserUsage
        public var value: Double
    }

    /// Abaixo destes valores o item não entra: CPU 0,05%, RAM 1 MiB, disco 1 KiB/s.
    public static let cpuMinimum = 0.05, memoryMinimumMB = 1.0, diskMinimum = 1024.0
    public static let defaultLimit = 5

    /// Valor do item na métrica, ou nil se ausente ou abaixo do mínimo. Disco é leitura + escrita e exige as duas taxas,
    /// como a linha de E/S (`WorkerFormat.rates`).
    public static func value(_ u: WorkerReading.UserUsage, _ metric: Metric) -> Double? {
        switch metric {
        case .cpu: return u.cpu.flatMap { $0 >= cpuMinimum ? $0 : nil }
        case .memory: return u.ram_mb.flatMap { $0 >= memoryMinimumMB ? $0 : nil }
        case .disk:
            guard let read = u.leitura_bs, let write = u.escrita_bs else { return nil }
            return read + write >= diskMinimum ? read + write : nil
        }
    }

    /// Do maior para o menor; empate pelo nome (sem diferenciar maiúsculas, depois exato).
    public static func rank(_ items: [WorkerReading.UserUsage], by metric: Metric, limit: Int = defaultLimit) -> [Entry] {
        let entries = items.compactMap { item in value(item, metric).map { Entry(item: item, value: $0) } }
        let sorted = entries.sorted { a, b in
            if a.value != b.value { return a.value > b.value }
            let (x, y) = (a.item.nome.lowercased(), b.item.nome.lowercased())
            return x != y ? x < y : a.item.nome < b.item.nome
        }
        return Array(sorted.prefix(max(0, limit)))
    }

    public static func text(_ value: Double, _ metric: Metric) -> String {
        switch metric {
        case .cpu: return WorkerFormat.userCPU(value)
        case .memory: return WorkerFormat.userMemory(value)
        case .disk: return WorkerFormat.userDisk(value)
        }
    }

    public static func title(_ metric: Metric) -> String {
        switch metric {
        case .cpu: return "CPU"
        case .memory: return "Memória"
        case .disk: return "Disco"
        }
    }

    /// "1 min", "5 min" ou "30 s" para a janela da média; sem valor, nil.
    public static func windowText(_ seconds: Double?) -> String? {
        guard let s = WorkerFormat.valid(seconds), s >= 1 else { return nil }
        let whole = Int(s.rounded())
        return whole % 60 == 0 ? "\(whole / 60) min" : "\(whole) s"
    }
}

/// Seções da coluna do cartão (à direita das métricas ou abaixo delas).
public enum CardSection: String, Equatable, Sendable {
    case accounts, users, volumes

    /// Contas de IA quando a máquina tem contas, ou quando não publica nenhum dos blocos novos (como antes: "—"). Usuários e
    /// volumes quando presentes. Todas as contas ocultas no PC escondem só a seção de contas.
    public static func sections(for w: WorkerSnapshot) -> [CardSection] {
        let users = w.reading?.usuarios != nil, volumes = w.reading?.isFileServer == true
        let hasAccounts = !(w.reading?.ia?.contas ?? []).isEmpty
        var list: [CardSection] = []
        if w.showsAccounts && (hasAccounts || (!users && !volumes)) { list.append(.accounts) }
        if users { list.append(.users) }
        if volumes { list.append(.volumes) }
        return list
    }
}

extension WorkerFormat {
    /// Uma casa decimal fixa ("1,0"), arredondando para cima no meio: 0,05 vira "0,1", não "0,0".
    private static func fixedOneDecimal(_ value: Double) -> String {
        let f = NumberFormatter()
        f.locale = Locale(identifier: "pt_BR"); f.numberStyle = .decimal
        f.minimumFractionDigits = 1; f.maximumFractionDigits = 1; f.roundingMode = .halfUp
        return f.string(from: NSNumber(value: value)) ?? missing
    }
    /// CPU de um usuário: uma casa fixa abaixo de 10 ("0,4%", "1,0%"), inteiro a partir daí ("12%").
    public static func userCPU(_ v: Double?) -> String {
        guard let v = valid(v) else { return missing }
        return v < 9.95 ? fixedOneDecimal(v) + "%" : "\(Int(v.rounded()))%"
    }
    /// RAM de um usuário (MiB): MB abaixo de 1 GiB ("977 MB") e, daí em diante, GB com uma casa fixa ("1,0 GB", "1,4 GB").
    public static func userMemory(_ mb: Double?) -> String {
        guard let mb = valid(mb) else { return missing }
        return mb.rounded() < 1024 ? "\(Int(mb.rounded())) MB" : fixedOneDecimal(mb / 1024) + " GB"
    }
    /// Espaço em disco de um usuário (bytes), base 1024: "347 MB", "27,5 GB" e, a partir de 1024 GB, "1,5 TB". A unidade sai do
    /// valor já arredondado: nunca "1024 MB" nem "1024,0 GB". `short` tira o ",0" ("50 GB"), para a fala da cota.
    public static func userSpace(_ bytes: Double?, short: Bool = false) -> String {
        guard let bytes = valid(bytes) else { return missing }
        let mb = bytes / 1_048_576
        if mb.rounded() < 1024 { return "\(Int(mb.rounded())) MB" }
        let gb = mb / 1024
        let tera = (gb * 10).rounded() / 10 >= 1024
        // Sem separador de milhar: "1023,5 GB" cabe na coluna das paradas.
        var text = fixedOneDecimal(tera ? gb / 1024 : gb).replacingOccurrences(of: ".", with: "")
        if short, text.hasSuffix(",0") { text.removeLast(2) }
        return text + (tera ? " TB" : " GB")
    }
    /// Disco de um usuário (bytes/s): "12 KB/s", "3,4 MB/s".
    public static func userDisk(_ bs: Double?) -> String {
        guard let bs = valid(bs) else { return missing }
        let mega = bs >= 1_048_576
        return rateNumber(bs, mega: mega) + (mega ? " MB/s" : " KB/s")
    }

    /// Tamanho de volume: GB, ou TB a partir de 1024 GB.
    public static func volumeSize(_ gb: Double?) -> String {
        guard let gb = valid(gb) else { return missing }
        return gb >= 1024 ? number(gb / 1024, digits: 1) + " TB" : gigabytes(gb) + " GB"
    }
    /// "690 GB livres de 1,8 TB".
    public static func volumeSpace(_ v: WorkerReading.Volume) -> String {
        "\(volumeSize(v.livre_gb)) livres de \(volumeSize(v.total_gb))"
    }
    /// "690 GB · 62%": o livre e o % ocupado.
    public static func volumeShort(_ v: WorkerReading.Volume) -> String {
        "\(volumeSize(v.livre_gb)) · \(percent(v.usedPercent))"
    }
}

extension WorkerReading.Disco: Decodable {
    private enum CodingKeys: String, CodingKey { case id, temp }
    /// Tolerante: campo de tipo trocado vira ausente. Item que não é objeto lança, e o `Lenient` o descarta.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.init(id: ((try? c.decodeIfPresent(String.self, forKey: .id)) ?? nil)?.nonEmpty,
                  temp: WorkerFormat.valid((try? c.decodeIfPresent(Double.self, forKey: .temp)) ?? nil))
    }
}
